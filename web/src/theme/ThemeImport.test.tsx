import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { OpenVsxInstall } from "../api/generated/OpenVsxInstall";
import type { OpenVsxResult } from "../api/generated/OpenVsxResult";
import type { OpenVsxSearch } from "../api/generated/OpenVsxSearch";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemePick } from "../api/generated/ThemePick";
import type { OpenVsxClient, ThemeChoice, ThemeClient, ThemeGuard } from "../api/themes";
import { parseJsonc } from "./import/jsonc";
import type { ThemePainter } from "./paint";
import type { ThemeFile } from "./schema";
import { ThemeLibrary } from "./library";
import { nearMatch } from "./near";
import { ThemeImport } from "./ThemeImport";

const TIMEOUT = 20_000;
const fixture = (name: string) => readFileSync(join(__dirname, "import", "fixtures", name), "utf8");
const DRACULA = fixture("dracula.vscode.jsonc");

function fakeThemes(library: StoredTheme[] = [], start: ThemePick | null = null) {
  let pick = start;
  let stored = [...library];
  let clock = 0;
  const saves: [string, ThemeFile, ThemeGuard | undefined][] = [];
  const picks: ThemeChoice[] = [];
  const client: ThemeClient = {
    list: vi.fn(async () => ({
      version: 1,
      defaultTheme: "dispatch",
      maxThemes: 50,
      builtins: [],
      themes: stored,
      pick,
      active: { light: pick?.light ?? null, dark: pick?.dark ?? null },
      rev: null,
      discarded: [],
    })),
    save: vi.fn(async (id: string, file: unknown, guard?: ThemeGuard) => {
      saves.push([id, file as ThemeFile, guard]);
      const have = stored.find((t) => t.id === id);
      if (guard && ("create" in guard ? have : have?.version !== guard.version)) throw new ApiError("http", `theme "${id}" changed since it was read`, 412, null);
      clock += 1;
      const theme = { id, name: (file as ThemeFile).name, file: file as ThemeFile, updatedAt: "2026-12-09T00:00:00Z", version: `v${clock}` };
      stored = [...stored.filter((t) => t.id !== id), theme];
      return { theme, active: { light: pick?.light ?? null, dark: pick?.dark ?? null }, rev: `s${clock}` };
    }),
    remove: vi.fn(),
    pick: vi.fn(async (choice: ThemeChoice) => {
      picks.push(choice);
      const previous = pick;
      pick = "theme" in choice ? { light: choice.theme, dark: choice.theme } : { light: pick?.light ?? null, dark: pick?.dark ?? null, ...choice };
      const previousVersions = Object.fromEntries(
        stored.filter((t) => t.id === previous?.light || t.id === previous?.dark).map((t) => [t.id, t.version]),
      );
      return { pick, previous, previousVersions, active: { light: pick.light, dark: pick.dark }, rev: `r${picks.length}` };
    }),
    describe: vi.fn(),
  };
  const sneak = (theme: StoredTheme) => {
    stored = [...stored.filter((t) => t.id !== theme.id), theme];
  };
  return { client, saves, picks, sneak };
}

function fakePainter() {
  const log: string[] = [];
  const painter: ThemePainter = {
    preview: (theme, dark) => log.push(`preview ${theme[dark ? "dark" : "light"].canvas}`),
    restore: () => log.push("restore"),
    hold: (theme) => log.push(theme ? `hold ${theme.dark.canvas}` : "hold"),
    release: () => log.push("release"),
    commit: async (rev) => {
      log.push(`commit ${rev}`);
    },
  };
  return { painter, log };
}

const vscode = (text: string) => {
  const parsed = parseJsonc(text);
  if (!parsed.ok) throw new Error(parsed.message);
  return parsed.value as OpenVsxInstall["themes"][number]["theme"];
};

const EXT: OpenVsxResult = {
  namespace: "acme",
  name: "night",
  version: "1.2.0",
  displayName: "Acme Night",
  description: "A dark theme",
  license: "MIT",
  downloads: 10,
  themes: 1,
  icon: null,
};

function fakeOpenVsx(themes: OpenVsxInstall["themes"], fail?: ApiError) {
  const client: OpenVsxClient = {
    search: vi.fn(async (query: string) => ({ query, offset: 0, nextOffset: null, fallback: false, results: [{ ...EXT, themes: themes.length }] })),
    install: vi.fn(async (ext) => {
      if (fail) throw fail;
      return { ...ext, displayName: EXT.displayName, license: "MIT", icon: null, themes };
    }),
  };
  return client;
}

function mount(themes: ThemeClient, openVsx: OpenVsxClient = fakeOpenVsx([])) {
  const { painter, log } = fakePainter();
  const { unmount } = render(<ThemeImport themes={themes} openVsx={openVsx} active painter={painter} />);
  return { log, unmount };
}

const MINE: StoredTheme = { id: "dracula", name: "Dracula", updatedAt: "2026-12-01T00:00:00Z", version: "mine", file: { version: 1, name: "Dracula", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" } };

const QUAY: StoredTheme = {
  ...MINE, id: "quay", name: "Quay", version: "quay-1",
  file: { version: 1, name: "Quay", appearance: "dark", canvas: "#1c2024", accent: "#4ea1e8" },
};

describe("ThemeImport from a file or paste", () => {
  it(
    "previews a pasted theme, saves it, applies it and undoes the apply",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes([QUAY], { light: "quay", dark: "quay" });
      const { log } = mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      expect(await screen.findByRole("heading", { name: "Preview" })).toBeVisible();
      expect(screen.getByLabelText("Name")).toHaveValue("Dracula");
      expect(log).toContain("preview #282a36");
      await user.click(screen.getByRole("button", { name: "Save and apply" }));
      expect(await screen.findByText("Theme: Dracula.")).toBeVisible();
      expect(saves.map(([id, f, expect]) => [id, f.name, expect])).toEqual([["dracula", "Dracula", { create: true }]]);
      expect(picks).toEqual([{ theme: "dracula" }]);
      expect(log).toEqual(expect.arrayContaining(["hold #282a36", "commit r1"]));
      expect(screen.queryByRole("heading", { name: "Preview" })).toBeNull();
      expect(screen.getByLabelText("Or paste a theme")).toHaveValue("");
      await user.click(screen.getByRole("button", { name: "Undo" }));
      expect(await screen.findByText("Restored the previous theme.")).toBeVisible();
      expect(picks[1]).toEqual({ light: "quay", dark: "quay" });
      expect(vi.mocked(client.pick).mock.calls[1]?.[1]).toEqual({ quay: "quay-1" });
    },
    TIMEOUT,
  );

  it.each(["light", "dark"] as const)("limits import and Undo to %s mode", async (target) => {
    const user = userEvent.setup();
    const previous = { light: "linen", dark: "fjord" };
    const { client, picks } = fakeThemes([], previous);
    const { painter } = fakePainter();
    const openVsx = fakeOpenVsx([]);
    const { rerender } = render(<ThemeImport themes={client} openVsx={openVsx} active target={target} painter={painter} />);
    await waitFor(() => expect(client.list).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
    expect(await screen.findByText(new RegExp(`changes ${target} mode for everyone`))).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Save and apply" }));
    await screen.findByRole("button", { name: "Undo" });
    expect(picks).toEqual([{ [target]: "dracula" }]);
    rerender(<ThemeImport themes={client} openVsx={openVsx} active target="both" painter={painter} />);
    await user.click(screen.getByRole("button", { name: "Undo" }));
    await screen.findByText("Restored the previous theme.");
    expect(picks[1]).toEqual({ [target]: previous[target] });
  });

  it("retires an import's Undo only when its mode changes, even if later selected again", async () => {
    const user = userEvent.setup();
    const { client } = fakeThemes([], { light: "linen", dark: "fjord" });
    const library = new ThemeLibrary(client);
    render(<ThemeImport themes={client} library={library} openVsx={fakeOpenVsx([])} active target="dark" painter={fakePainter().painter} />);
    await waitFor(() => expect(client.list).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
    await user.click(await screen.findByRole("button", { name: "Save and apply" }));
    await screen.findByRole("button", { name: "Undo" });
    act(() => library.setActive({ light: "fjord", dark: "dracula" }));
    expect(screen.getByRole("button", { name: "Undo" })).toBeVisible();
    act(() => library.setActive({ light: "fjord", dark: "harbor" }));
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    act(() => library.setActive({ light: "fjord", dark: "dracula" }));
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  async function replaceDark() {
    const user = userEvent.setup();
    const { client, picks, saves } = fakeThemes([MINE], { light: "linen", dark: "fjord" });
    const library = new ThemeLibrary(client);
    render(<ThemeImport themes={client} library={library} openVsx={fakeOpenVsx([])} active target="dark" painter={fakePainter().painter} />);
    await waitFor(() => expect(client.list).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
    await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
    const undo = await screen.findByRole("button", { name: "Undo" });
    return { user, library, client, picks, saves, undo };
  }

  it("offers only a guarded file restore after a replacement's mode changes", async () => {
    const { user, library, picks, saves } = await replaceDark();
    await act(async () => { await library.pick({ dark: "harbor" }, fakePainter().painter); });
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Restore file" }));
    expect(await screen.findByText("Restored Dracula.")).toBeVisible();
    expect(saves[1]).toEqual(["dracula", MINE.file, { version: "v1" }]);
    expect(picks).toEqual([{ dark: "dracula" }, { dark: "harbor" }]);
    expect(library.snapshot().active.dark).toBe("harbor");
  });

  it("drops a superseded import before its delayed stylesheet can publish Undo", async () => {
    const user = userEvent.setup();
    const { client } = fakeThemes([], { light: "linen", dark: "fjord" });
    const library = new ThemeLibrary(client);
    const { painter } = fakePainter();
    let finish!: () => void;
    painter.commit = () => new Promise<void>((resolve) => { finish = resolve; });
    render(<ThemeImport themes={client} library={library} openVsx={fakeOpenVsx([])} active target="dark" painter={painter} />);
    await waitFor(() => expect(client.list).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
    await user.click(await screen.findByRole("button", { name: "Save and apply" }));
    await waitFor(() => expect(library.snapshot().active.dark).toBe("dracula"));
    await act(async () => {
      await library.pick({ dark: "harbor" }, fakePainter().painter);
      await library.pick({ dark: "dracula" }, fakePainter().painter);
      finish();
    });
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    expect(screen.queryByText("Dark theme: Dracula.")).toBeNull();
  });

  it("checks the assignment again after Undo waits for the file restore", async () => {
    const { user, library, client, picks, undo } = await replaceDark();
    const save = client.save.bind(client);
    let finish!: () => void;
    vi.mocked(client.save).mockImplementationOnce(async (...args) => {
      await new Promise<void>((resolve) => { finish = resolve; });
      return save(...args);
    });
    await user.click(undo);
    await act(async () => {
      await library.pick({ dark: "harbor" }, fakePainter().painter);
      finish();
    });
    expect(picks).toEqual([{ dark: "dracula" }, { dark: "harbor" }]);
    expect(library.snapshot().active.dark).toBe("harbor");
  });

  it("uses the restored version when Undo picks a replaced theme in one mode", async () => {
    const user = userEvent.setup();
    const { client } = fakeThemes([MINE, QUAY], { light: QUAY.id, dark: MINE.id });
    render(<ThemeImport themes={client} openVsx={fakeOpenVsx([])} active target="dark" painter={fakePainter().painter} />);
    await waitFor(() => expect(client.list).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
    await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
    await user.click(await screen.findByRole("button", { name: "Undo" }));
    await screen.findByText("Restored Dracula and the previous theme.");
    expect(vi.mocked(client.pick).mock.calls.map((call) => call.slice(0, 2))).toEqual([
      [{ dark: MINE.id }, { dracula: "v1" }],
      [{ dark: MINE.id }, { dracula: "v2" }],
    ]);
  });

  it.each([false, true])("rechecks Dark when a Light pick overlaps restore (newer Dark pick: %s)", async (changed) => {
    const { user, library, client, picks, undo } = await replaceDark();
    const save = client.save.bind(client);
    vi.mocked(client.save).mockImplementationOnce(async (...args) => {
      await library.pick({ light: "harbor" }, fakePainter().painter);
      if (changed) await client.pick({ dark: "harbor" });
      return save(...args);
    });
    await user.click(undo);
    const dark = changed ? "harbor" : "fjord";
    await waitFor(() => expect(library.snapshot().active).toEqual({ light: "harbor", dark }));
    expect(picks).toEqual([{ dark: "dracula" }, { light: "harbor" }, { dark }]);
  });

  it("keeps a newer assignment reported by the version-guarded file restore", async () => {
    const { user, library, client, picks, undo } = await replaceDark();
    await client.pick({ dark: "harbor" });
    await user.click(undo);
    expect(library.snapshot().active.dark).toBe("harbor");
    expect(picks).toEqual([{ dark: "dracula" }, { dark: "harbor" }]);
  });

  it("tracks intermediate assignments separately for each mode while writes queue", async () => {
    const { client } = fakeThemes([], { light: "linen", dark: "fjord" });
    const library = new ThemeLibrary(client);
    const pick = (choice: ThemeChoice) => library.pick(choice, fakePainter().painter);
    const [dark, light] = await Promise.all([pick({ dark: "harbor" }), pick({ light: "fjord" })]);
    expect(dark.isCurrent()).toBe(true);
    expect(light.isCurrent()).toBe(true);
    await Promise.all([pick({ dark: "linen" }), pick({ dark: "harbor" })]);
    expect(dark.isCurrent()).toBe(false);
    expect(light.isCurrent()).toBe(true);
  });

  it("warns when replacing an imported theme would repaint the other mode", async () => {
    const user = userEvent.setup();
    const { client, picks, saves } = fakeThemes([MINE], { light: MINE.id, dark: null });
    render(<ThemeImport themes={client} openVsx={fakeOpenVsx([])} active target="dark" painter={fakePainter().painter} />);
    await waitFor(() => expect(client.list).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
    expect(await screen.findByText(/Replacing it also changes light mode/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Keep both and apply" }));
    await screen.findByRole("button", { name: "Undo" });
    expect(saves[0]?.[0]).not.toEqual(MINE.id);
    expect(picks).toEqual([{ dark: saves[0]![0] }]);
  });

  it(
    "renames, replaces or keeps both on a name clash",
    async () => {
      const user = userEvent.setup();
      const { client, saves } = fakeThemes([MINE]);
      mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      expect(await screen.findByText(/A theme named “Dracula” is already in your library/)).toBeVisible();
      expect(screen.queryByRole("button", { name: "Save and apply" })).toBeNull();
      await user.click(screen.getByRole("button", { name: "Replace and apply" }));
      await screen.findByText("Theme: Dracula.");
      expect(saves.at(-1)?.[0]).toBe("dracula");
      expect(saves.at(-1)?.[2]).toEqual({ version: MINE.version });

      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Keep both and apply" }));
      await screen.findByText("Theme: Dracula 2.");
      expect(saves.at(-1)?.[0]).toBe("dracula-2");

      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      const name = await screen.findByLabelText("Name");
      await user.clear(name);
      await user.type(name, "Count");
      expect(screen.queryByText(/already in your library/)).toBeNull();
      await user.click(screen.getByRole("button", { name: "Save and apply" }));
      await screen.findByText("Theme: Count.");
      expect(saves.at(-1)?.[0]).toBe("count");
    },
    TIMEOUT,
  );

  it(
    "asks before replacing a theme that Undo could not save back",
    async () => {
      const user = userEvent.setup();
      const muddy: StoredTheme = { ...MINE, file: { ...MINE.file, colors: { text: "#121a22" } } };
      const { client, saves } = fakeThemes([muddy]);
      mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
      expect(screen.getByRole("alert")).toHaveTextContent("The saved Dracula no longer passes the board's checks, so Undo cannot bring it back after you replace it.");
      expect(screen.getByRole("button", { name: "Keep it" })).toHaveFocus();
      expect(screen.queryByRole("button", { name: "Keep both and apply" })).toBeNull();
      await user.click(screen.getByRole("button", { name: "Keep it" }));
      expect(screen.getByRole("button", { name: "Replace and apply" })).toHaveFocus();
      expect(saves).toEqual([]);
      await user.click(screen.getByRole("button", { name: "Replace and apply" }));
      await user.click(screen.getByRole("button", { name: "Replace for good" }));
      await screen.findByText("Theme: Dracula.");
      expect(saves).toHaveLength(1);
      await user.click(screen.getByRole("button", { name: "Undo" }));
      await screen.findByText("Restored the previous theme.");
      expect(saves).toHaveLength(1);
    },
    TIMEOUT,
  );

  it(
    "reloads the library and saves nothing when another browser saved the same theme first",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks, sneak } = fakeThemes();
      mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalledTimes(1));
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await screen.findByRole("heading", { name: "Preview" });
      sneak(MINE);
      await user.click(screen.getByRole("button", { name: "Save and apply" }));
      expect(await screen.findByRole("alert")).toHaveTextContent("Dracula was not saved");
      expect(client.list).toHaveBeenCalledTimes(2);
      expect(picks).toEqual([]);
      expect(screen.getByText(/A theme named “Dracula” is already in your library/)).toBeVisible();
      await user.click(screen.getByRole("button", { name: "Replace and apply" }));
      expect(await screen.findByText("Theme: Dracula.")).toBeVisible();
      expect(saves.at(-1)?.[2]).toEqual({ version: MINE.version });
    },
    TIMEOUT,
  );

  it(
    "says so and blocks saving when the library cannot be reloaded after a conflict",
    async () => {
      const user = userEvent.setup();
      const { client, picks, sneak } = fakeThemes();
      const list = client.list as ReturnType<typeof vi.fn>;
      mount(client);
      await waitFor(() => expect(list).toHaveBeenCalledTimes(1));
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await screen.findByRole("heading", { name: "Preview" });
      sneak(MINE);
      list.mockImplementationOnce(async () => {
        throw new ApiError("network", "the board did not answer");
      });
      await user.click(screen.getByRole("button", { name: "Save and apply" }));
      expect(await screen.findByRole("alert")).toHaveTextContent("Your library could not be reloaded");
      expect(screen.getByRole("button", { name: "Save and apply" })).toBeDisabled();
      let answer: () => void = () => {};
      const real = list.getMockImplementation() as ThemeClient["list"];
      list.mockImplementationOnce(async () => {
        await new Promise<void>((done) => {
          answer = done;
        });
        return real();
      });
      await user.click(screen.getByRole("button", { name: "Retry" }));
      expect(screen.getByRole("button", { name: "Save and apply" })).toBeDisabled();
      answer();
      expect(await screen.findByText(/A theme named “Dracula” is already in your library/)).toBeVisible();
      expect(screen.getByRole("button", { name: "Replace and apply" })).toBeEnabled();
      expect(picks).toEqual([]);
    },
    TIMEOUT,
  );

  it(
    "keeps but does not apply a replacement whose save answers after the panel closed",
    async () => {
      const user = userEvent.setup();
      const { client, picks } = fakeThemes([MINE]);
      const save = client.save as ReturnType<typeof vi.fn>;
      const real = save.getMockImplementation() as ThemeClient["save"];
      let finish: () => void = () => {};
      save.mockImplementationOnce(async (...args: Parameters<ThemeClient["save"]>) => {
        await new Promise<void>((done) => {
          finish = done;
        });
        return real(...args);
      });
      const { unmount, log } = mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
      await waitFor(() => expect(save).toHaveBeenCalled());
      unmount();
      finish();
      await waitFor(() => expect(save).toHaveReturned());
      await new Promise((r) => setTimeout(r, 20));
      expect(picks).toEqual([]);
      expect(log).toContain("commit s1");
    },
    TIMEOUT,
  );

  it(
    "puts the replaced file back but picks nothing when Undo answers after the panel closed",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes([MINE, QUAY], { light: "quay", dark: "quay" });
      const { unmount, log } = mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
      await screen.findByText("Theme: Dracula.");
      const save = client.save as ReturnType<typeof vi.fn>;
      const real = save.getMockImplementation() as ThemeClient["save"];
      let finish: () => void = () => {};
      save.mockImplementationOnce(async (...args: Parameters<ThemeClient["save"]>) => {
        await new Promise<void>((done) => {
          finish = done;
        });
        return real(...args);
      });
      await user.click(screen.getByRole("button", { name: "Undo" }));
      await waitFor(() => expect(saves.length).toBe(1));
      unmount();
      finish();
      await waitFor(() => expect(saves.length).toBe(2));
      await new Promise((r) => setTimeout(r, 20));
      expect(saves[1]?.[1]).toEqual(MINE.file);
      expect(picks).toEqual([{ theme: "dracula" }]);
      expect(log).toContain("commit s2");
    },
    TIMEOUT,
  );

  it(
    "drops a file read that a newer paste overtook",
    async () => {
      const { client } = fakeThemes();
      mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      let answer: (text: string) => void = () => {};
      const file = new File(["x"], "old.json", { type: "application/json" });
      vi.spyOn(file, "text").mockImplementation(
        () =>
          new Promise<string>((done) => {
            answer = done;
          }),
      );
      fireEvent.drop(screen.getByTestId("theme-drop"), { dataTransfer: { files: [file] } });
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      expect(await screen.findByLabelText("Name")).toHaveValue("Dracula");
      answer(JSON.stringify({ version: 1, name: "Old File", appearance: "dark", canvas: "#1c2128", accent: "#d29922" }));
      await new Promise((r) => setTimeout(r, 20));
      expect(screen.getByLabelText("Name")).toHaveValue("Dracula");
    },
    TIMEOUT,
  );

  it(
    "offers to put the replaced theme back when the apply fails",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes([MINE]);
      (client.pick as ReturnType<typeof vi.fn>).mockImplementationOnce(async () => {
        throw new ApiError("http", "the board refused the pick", 500);
      });
      mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
      expect(await screen.findByRole("alert")).toHaveTextContent("could not apply it");
      await user.click(screen.getByRole("button", { name: "Undo" }));
      expect(await screen.findByText("Restored Dracula.")).toBeVisible();
      expect(saves.at(-1)?.[1]).toEqual(MINE.file);
      expect(picks).toEqual([]);
    },
    TIMEOUT,
  );

  it(
    "leaves a newer pick on the page when the apply after a save is refused",
    async () => {
      const user = userEvent.setup();
      const { client, picks } = fakeThemes([QUAY], { light: "quay", dark: "quay" });
      const library = new ThemeLibrary(client);
      const { painter, log } = fakePainter();
      render(<ThemeImport themes={client} openVsx={fakeOpenVsx([])} active painter={painter} library={library} />);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      const pick = client.pick as ReturnType<typeof vi.fn>;
      const real = pick.getMockImplementation() as ThemeClient["pick"];
      let land: () => void = () => {};
      pick.mockImplementationOnce(async (choice: ThemeChoice) => {
        await new Promise<void>((done) => {
          land = done;
        });
        return real(choice);
      });
      pick.mockImplementationOnce(async () => {
        throw new ApiError("http", "the board refused the pick", 500);
      });
      let finish: () => void = () => {};
      pick.mockImplementationOnce(async (choice: ThemeChoice) => {
        await new Promise<void>((done) => {
          finish = done;
        });
        return real(choice);
      });
      const other = fakePainter().painter;
      const older = library.pick({ theme: "linen" }, other);
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Save and apply" }));
      await waitFor(() => expect(log).toContain("hold #282a36"));
      const newer = library.pick({ theme: "fjord" }, other);
      const reads = (client.list as ReturnType<typeof vi.fn>).mock.calls.length;
      land();
      await older;
      expect(await screen.findByRole("alert")).toHaveTextContent("could not apply it");
      expect(log.some((l) => l.startsWith("commit s"))).toBe(false);
      finish();
      await newer;
      await waitFor(() => expect((client.list as ReturnType<typeof vi.fn>).mock.calls.length).toBeGreaterThan(reads));
      expect(picks).toEqual([{ theme: "linen" }, { theme: "fjord" }]);
      expect(log).toContain("release");
      expect(log.some((l) => l.startsWith("commit s"))).toBe(false);
      expect(library.snapshot().active).toEqual({ light: "fjord", dark: "fjord" });
    },
    TIMEOUT,
  );

  it(
    "reads the board's pick when the apply is refused after another page changed it",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes([QUAY], { light: "quay", dark: "quay" });
      const library = new ThemeLibrary(client);
      const { painter, log } = fakePainter();
      render(<ThemeImport themes={client} openVsx={fakeOpenVsx([])} active painter={painter} library={library} />);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      const save = client.save as ReturnType<typeof vi.fn>;
      const real = save.getMockImplementation() as ThemeClient["save"];
      let finish: () => void = () => {};
      save.mockImplementationOnce(async (...args: Parameters<ThemeClient["save"]>) => {
        await new Promise<void>((done) => {
          finish = done;
        });
        return real(...args);
      });
      const other = (client.pick as ReturnType<typeof vi.fn>).getMockImplementation() as ThemeClient["pick"];
      (client.pick as ReturnType<typeof vi.fn>).mockImplementationOnce(async () => {
        throw new ApiError("http", "the board refused the pick", 500);
      });
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Save and apply" }));
      await waitFor(() => expect(save).toHaveBeenCalled());
      const reads = (client.list as ReturnType<typeof vi.fn>).mock.calls.length;
      await other({ theme: "fjord" });
      finish();
      expect(await screen.findByRole("alert")).toHaveTextContent("could not apply it");
      await waitFor(() => expect((client.list as ReturnType<typeof vi.fn>).mock.calls.length).toBeGreaterThan(reads));
      await waitFor(() => expect(library.snapshot().active).toEqual({ light: "fjord", dark: "fjord" }));
      expect(log.some((l) => l.startsWith("commit s"))).toBe(false);
    },
    TIMEOUT,
  );

  it(
    "puts the replaced theme back on Undo, unless it changed since",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks, sneak } = fakeThemes([MINE, QUAY], { light: "quay", dark: "quay" });
      mount(client);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
      await screen.findByText("Theme: Dracula.");
      const replaced = saves.length;
      await user.click(screen.getByRole("button", { name: "Undo" }));
      expect(await screen.findByText("Restored Dracula and the previous theme.")).toBeVisible();
      expect(saves.length).toBe(replaced + 1);
      expect(saves.at(-1)?.[1]).toEqual(MINE.file);
      expect(picks.at(-1)).toEqual({ light: "quay", dark: "quay" });

      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await user.click(await screen.findByRole("button", { name: "Replace and apply" }));
      await screen.findByText("Theme: Dracula.");
      const before = picks.length;
      sneak({ ...MINE, version: "changed" });
      await user.click(screen.getByRole("button", { name: "Undo" }));
      expect(await screen.findByRole("alert")).toHaveTextContent("Could not undo: Dracula changed after the import replaced it");
      expect(picks.length).toBe(before);
    },
    TIMEOUT,
  );

  it(
    "offers Retry on the preview when the library failed to load",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes();
      const list = client.list as ReturnType<typeof vi.fn>;
      const real = list.getMockImplementation()!;
      list.mockImplementationOnce(async () => {
        throw new ApiError("network", "the board did not answer");
      });
      mount(client);
      fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: DRACULA } });
      await screen.findByRole("heading", { name: "Preview" });
      expect(await screen.findByText(/Could not load your themes/)).toBeVisible();
      expect(screen.getByRole("button", { name: "Save and apply" })).toBeDisabled();
      list.mockImplementation(real);
      await user.click(screen.getByRole("button", { name: "Retry" }));
      await waitFor(() => expect(screen.getByRole("button", { name: "Save and apply" })).toBeEnabled());
    },
    TIMEOUT,
  );

  it("names the source field of a refused import", async () => {
    const { client, saves } = fakeThemes();
    mount(client);
    fireEvent.change(screen.getByLabelText("Or paste a theme"), { target: { value: '{"colors": {"editor.background": "teal-ish"}}' } });
    const head = await screen.findByRole("heading", { name: /Could not import the pasted text as a VS Code theme/ });
    const box = head.closest("section")!;
    expect(within(box).getByText(/colors\["editor\.background"\]: must be a hex/)).toBeVisible();
    expect(saves).toEqual([]);
  });

  it("refuses a dropped file over the size cap without reading it", async () => {
    const { client } = fakeThemes();
    mount(client);
    const file = new File(["x"], "huge.json", { type: "application/json" });
    Object.defineProperty(file, "size", { value: 300 * 1024 });
    const text = vi.spyOn(file, "text");
    fireEvent.drop(screen.getByTestId("theme-drop"), { dataTransfer: { files: [file] } });
    expect(await screen.findByText("the file is larger than 256 KiB")).toBeVisible();
    expect(text).not.toHaveBeenCalled();
  });
});

describe("ThemeImport from Open VSX", () => {
  it(
    "previews a one-palette extension and saves it only on Save and apply",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes();
      const ovsx = fakeOpenVsx([{ label: "Acme Night", uiTheme: "vs-dark", theme: vscode(DRACULA) }]);
      const { log } = mount(client, ovsx);
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      expect(await screen.findByRole("heading", { name: "Preview" })).toBeVisible();
      expect(log).toContain("preview #282a36");
      expect(saves).toEqual([]);
      expect(ovsx.search).toHaveBeenCalledTimes(1);
      expect(ovsx.install).toHaveBeenCalledWith({ namespace: "acme", name: "night", version: "1.2.0" }, { signal: expect.any(AbortSignal) });
      await user.click(screen.getByRole("button", { name: "Save and apply" }));
      expect(await screen.findByText("Theme: Acme Night.")).toBeVisible();
      expect(saves.map(([id, , expect]) => [id, expect])).toEqual([["acme-night", { create: true }]]);
      expect(picks).toEqual([{ theme: "acme-night" }]);
    },
    TIMEOUT,
  );

  it(
    "reads Markdown in an extension's name as plain text",
    async () => {
      const user = userEvent.setup();
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx([{ label: "Night", uiTheme: "vs-dark", theme }, { label: "Night Soft", uiTheme: "vs-dark", theme }]);
      const displayName = "[Acme](https://acme.example) **Night**";
      vi.mocked(ovsx.search).mockImplementation(async (query) => ({ query, offset: 0, nextOffset: null, fallback: false, results: [{ ...EXT, displayName, themes: 2 }] }));
      vi.mocked(ovsx.install).mockImplementation(async (ext) => ({ ...ext, displayName, license: "MIT", icon: null, themes: [{ label: "Night", uiTheme: "vs-dark", theme }, { label: "Night Soft", uiTheme: "vs-dark", theme }] }));
      mount(fakeThemes().client, ovsx);
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      expect(await screen.findByRole("heading", { name: "Palettes in Acme Night" })).toBeVisible();
    },
    TIMEOUT,
  );

  it(
    "lists every palette of a several-palette extension and previews the picked one before saving it",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes();
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx([
        { label: "Night", uiTheme: "vs-dark", theme },
        { label: "Night Soft", uiTheme: "vs-dark", theme: { ...theme, colors: { ...theme.colors, "editor.background": "#303040" } } },
      ]);
      const { log } = mount(client, ovsx);
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      expect(await screen.findByRole("heading", { name: "Palettes in Acme Night" })).toBeVisible();
      expect(saves).toEqual([]);
      const soft = screen.getByRole("button", { name: /Night Soft/ });
      fireEvent.pointerEnter(soft);
      expect(log.at(-1)).toBe("preview #303040");
      await user.click(soft);
      expect(await screen.findByRole("heading", { name: "Preview" })).toBeVisible();
      expect(saves).toEqual([]);
      await user.click(screen.getByRole("button", { name: "Back" }));
      await user.click(await screen.findByRole("button", { name: /Night Soft/ }));
      await user.click(await screen.findByRole("button", { name: "Save and apply" }));
      expect(await screen.findByText("Theme: Night Soft.")).toBeVisible();
      expect(saves.map(([id]) => id)).toEqual(["night-soft"]);
      expect(picks).toEqual([{ theme: "night-soft" }]);
    },
    TIMEOUT,
  );

  it(
    "opens the preview for a palette whose name is already in the library",
    async () => {
      const user = userEvent.setup();
      const { client, saves } = fakeThemes([{ ...MINE, id: "night", name: "Night" }]);
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx([
        { label: "Night", uiTheme: "vs-dark", theme },
        { label: "Night Soft", uiTheme: "vs-dark", theme },
      ]);
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      const night = await screen.findByRole("button", { name: /^Night\s*Name in use/ });
      await user.click(night);
      expect(await screen.findByText(/A theme named “Night” is already in your library/)).toBeVisible();
      expect(saves).toEqual([]);
    },
    TIMEOUT,
  );

  const PALETTES = ["Latte", "Frappe", "Macchiato", "Mocha"];
  const packOf = (palette: string) => ({ kind: "openvsx", label: "Acme Night", pack: { extension: "acme.night", version: "1.2.0", palette } });

  it(
    "saves every palette of an extension at once with its pack identity, applying none",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes();
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(PALETTES.map((label) => ({ label, uiTheme: "vs-dark", theme })));
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await user.click(await screen.findByRole("button", { name: "Save all palettes" }));
      expect(await screen.findByText("Saved 4 palettes of Acme Night to your library.")).toBeVisible();
      expect(saves.map(([id, file, guard]) => [id, file.name, file.source, guard])).toEqual(PALETTES.map((p) => [p.toLowerCase(), p, packOf(p), { create: true }]));
      expect(picks).toEqual([]);
      expect(screen.getByRole("heading", { name: "Palettes in Acme Night" })).toBeVisible();
      for (const p of PALETTES) expect(screen.getByRole("button", { name: new RegExp(`^${p}\\s*In your library$`) })).toBeVisible();
      expect(screen.getByRole("button", { name: "Save all palettes" })).toBeDisabled();
      expect(screen.getByText("Every palette that passes the board's checks is in your library.")).toBeVisible();
    },
    TIMEOUT,
  );

  it(
    "keeps the palette list open after saving one, then saves only the others",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes();
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(PALETTES.map((label) => ({ label, uiTheme: "vs-dark", theme })));
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await user.click(await screen.findByRole("button", { name: /^Mocha/ }));
      await user.click(await screen.findByRole("button", { name: "Save and apply" }));
      expect(await screen.findByText("Theme: Mocha.")).toBeVisible();
      expect(picks).toEqual([{ theme: "mocha" }]);
      expect(screen.getByRole("heading", { name: "Palettes in Acme Night" })).toBeVisible();
      expect(screen.getByRole("button", { name: /^Mocha\s*In your library$/ })).toBeVisible();
      expect(ovsx.install).toHaveBeenCalledTimes(1);
      await user.click(screen.getByRole("button", { name: "Save the other 3 palettes" }));
      expect(await screen.findByText("Saved 3 palettes of Acme Night to your library.")).toBeVisible();
      expect(saves.map(([id]) => id)).toEqual(["mocha", "latte", "frappe", "macchiato"]);
      expect(saves.map(([, file]) => file.source?.pack?.palette)).toEqual(["Mocha", "Latte", "Frappe", "Macchiato"]);
      expect(picks).toHaveLength(1);
    },
    TIMEOUT,
  );

  it(
    "asks once about palettes whose names are taken, keeping both or replacing with Undo",
    async () => {
      const user = userEvent.setup();
      const latte: StoredTheme = { ...MINE, id: "latte", name: "Latte", version: "old" };
      const { client, saves } = fakeThemes([latte]);
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(["Latte", "Mocha"].map((label) => ({ label, uiTheme: "vs-dark", theme })));
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      expect(await screen.findByRole("button", { name: /^Latte\s*Name in use$/ })).toBeVisible();
      await user.click(screen.getByRole("button", { name: "Save all palettes" }));
      const ask = screen.getByRole("group", { name: "Palettes whose names are in use" });
      expect(within(ask).getByText(/Your library already has a theme named “Latte”/)).toBeVisible();
      expect(within(ask).getByRole("button", { name: "Keep both" })).toHaveFocus();
      await user.click(within(ask).getByRole("button", { name: "Cancel" }));
      expect(saves).toEqual([]);
      await user.click(screen.getByRole("button", { name: "Save all palettes" }));
      await user.click(screen.getByRole("button", { name: "Replace them" }));
      expect(await screen.findByText("Saved 2 palettes of Acme Night to your library.")).toBeVisible();
      expect(saves.map(([id, file, guard]) => [id, file.name, guard])).toEqual([
        ["latte", "Latte", { version: "old" }],
        ["mocha", "Mocha", { create: true }],
      ]);
      await user.click(screen.getByRole("button", { name: "Undo" }));
      expect(await screen.findByText("Restored Latte.")).toBeVisible();
      expect(saves.at(-1)?.[1]).toEqual(MINE.file);
      expect(saves.at(-1)?.[2]).toEqual({ version: "v1" });
    },
    TIMEOUT,
  );

  it(
    "gives repeated palette names their own and replaces the taken one once",
    async () => {
      const user = userEvent.setup();
      const mocha: StoredTheme = { ...MINE, id: "mocha", name: "Mocha", version: "old" };
      const { client, saves } = fakeThemes([mocha]);
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(["Mocha", "MOCHA", "Mocha"].map((label) => ({ label, uiTheme: "vs-dark", theme })));
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await user.click(await screen.findByRole("button", { name: "Save all palettes" }));
      await user.click(screen.getByRole("button", { name: "Replace them" }));
      expect(await screen.findByText("Saved 3 palettes of Acme Night to your library.")).toBeVisible();
      expect(saves.map(([id, file, guard]) => [id, file.name, file.source?.pack?.palette, guard])).toEqual([
        ["mocha", "Mocha", "Mocha", { version: "old" }],
        ["mocha-2", "MOCHA 2", "MOCHA 2", { create: true }],
        ["mocha-3", "Mocha 3", "Mocha 3", { create: true }],
      ]);
    },
    TIMEOUT,
  );

  it(
    "never replaces a theme the question did not name, keeping both instead",
    async () => {
      const user = userEvent.setup();
      const latte: StoredTheme = { ...MINE, id: "latte", name: "Latte", version: "l0" };
      const { client, saves } = fakeThemes([latte]);
      const library = new ThemeLibrary(client);
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(["Latte", "Mocha"].map((label) => ({ label, uiTheme: "vs-dark", theme })));
      const save = client.save as ReturnType<typeof vi.fn>;
      const real = save.getMockImplementation() as ThemeClient["save"];
      let release: () => void = () => {};
      save.mockImplementationOnce(async (...args: Parameters<ThemeClient["save"]>) => {
        await new Promise<void>((done) => {
          release = done;
        });
        return real(...args);
      });
      const { painter } = fakePainter();
      render(<ThemeImport themes={client} openVsx={ovsx} library={library} active painter={painter} />);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await user.click(await screen.findByRole("button", { name: "Save all palettes" }));
      await user.click(screen.getByRole("button", { name: "Replace them" }));
      await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
      act(() => library.keep({ ...MINE, id: "mocha", name: "Mocha", version: "m0" }));
      release();
      expect(await screen.findByText("Saved 2 palettes of Acme Night to your library.")).toBeVisible();
      expect(saves.map(([id, file, guard]) => [id, file.name, guard])).toEqual([
        ["latte", "Latte", { version: "l0" }],
        ["mocha-2", "Mocha 2", { create: true }],
      ]);
    },
    TIMEOUT,
  );

  it(
    "undoes every replacement it still can, repaints the board and names the ones that changed",
    async () => {
      const user = userEvent.setup();
      const latte: StoredTheme = { ...MINE, id: "latte", name: "Latte", version: "l0" };
      const mocha: StoredTheme = { ...MINE, id: "mocha", name: "Mocha", version: "m0" };
      const { client, saves, sneak } = fakeThemes([latte, mocha], { light: "mocha", dark: "mocha" });
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(["Latte", "Mocha"].map((label) => ({ label, uiTheme: "vs-dark", theme })));
      const { log } = mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await user.click(await screen.findByRole("button", { name: "Save all palettes" }));
      expect(screen.getByText(/The board shows “Mocha”, so replacing it changes the board's colors to the new palette\./)).toBeVisible();
      await user.click(screen.getByRole("button", { name: "Replace them" }));
      expect(await screen.findByText("Saved 2 palettes of Acme Night to your library.")).toBeVisible();
      sneak({ ...latte, name: "Latte", version: "someone" });
      const before = log.length;
      await user.click(screen.getByRole("button", { name: "Undo" }));
      expect(await screen.findByText("Restored Mocha. Latte changed after the import replaced it, so the board keeps it as it is.")).toBeVisible();
      expect(saves.at(-1)?.[0]).toBe("mocha");
      expect(saves.at(-1)?.[1]).toEqual(MINE.file);
      expect(log.slice(before).some((l) => l.startsWith("commit"))).toBe(true);
    },
    TIMEOUT,
  );

  it(
    "keeps both when a palette's name is taken, saving it under the next free name",
    async () => {
      const user = userEvent.setup();
      const { client, saves } = fakeThemes([{ ...MINE, id: "latte", name: "Latte" }]);
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(["Latte", "Mocha"].map((label) => ({ label, uiTheme: "vs-dark", theme })));
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await user.click(await screen.findByRole("button", { name: "Save all palettes" }));
      await user.click(screen.getByRole("button", { name: "Keep both" }));
      expect(await screen.findByText("Saved 2 palettes of Acme Night to your library.")).toBeVisible();
      expect(saves.map(([id, file]) => [id, file.name, file.source?.pack?.palette])).toEqual([
        ["latte-2", "Latte 2", "Latte"],
        ["mocha", "Mocha", "Mocha"],
      ]);
      expect(screen.getByRole("button", { name: /^Latte\s*In your library as Latte 2$/ })).toBeVisible();
      expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    },
    TIMEOUT,
  );

  it(
    "stops a save-all at a conflict and says how far it got",
    async () => {
      const user = userEvent.setup();
      const { client, saves, sneak } = fakeThemes();
      const theme = vscode(DRACULA);
      const ovsx = fakeOpenVsx(PALETTES.map((label) => ({ label, uiTheme: "vs-dark", theme })));
      mount(client, ovsx);
      await waitFor(() => expect(client.list).toHaveBeenCalled());
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      sneak({ ...MINE, id: "frappe", name: "Someone else's" });
      await user.click(await screen.findByRole("button", { name: "Save all palettes" }));
      expect(await screen.findByText(/^Saved 1 palette of Acme Night to your library\. Frappe was not saved, because .*Your library is reloaded/)).toBeVisible();
      expect(saves.map(([id]) => id)).toEqual(["latte", "frappe"]);
    },
    TIMEOUT,
  );

  it(
    "drops an install that finishes after the panel closed",
    async () => {
      const user = userEvent.setup();
      const { client, saves, picks } = fakeThemes();
      const ovsx = fakeOpenVsx([{ label: "Acme Night", uiTheme: "vs-dark", theme: vscode(DRACULA) }]);
      let finish: () => void = () => {};
      let signal: AbortSignal | undefined;
      const real = (ovsx.install as ReturnType<typeof vi.fn>).getMockImplementation() as OpenVsxClient["install"];
      (ovsx.install as ReturnType<typeof vi.fn>).mockImplementation(async (ext: unknown, opts: { signal?: AbortSignal }) => {
        signal = opts.signal;
        await new Promise<void>((done) => {
          finish = done;
        });
        return real(ext as Parameters<OpenVsxClient["install"]>[0], opts);
      });
      const { unmount } = mount(client, ovsx);
      await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
      await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
      await waitFor(() => expect(signal).toBeDefined());
      unmount();
      expect(signal?.aborted).toBe(true);
      finish();
      await new Promise((r) => setTimeout(r, 20));
      expect(saves).toEqual([]);
      expect(picks).toEqual([]);
    },
    TIMEOUT,
  );

  const CATPPUCCIN: OpenVsxResult = {
    namespace: "catppuccin",
    name: "catppuccin-vsc",
    version: "3.17.0",
    displayName: "Catppuccin for VSCode",
    description: "Soothing pastel theme for VSCode",
    license: "MIT",
    downloads: 100,
    themes: 4,
    icon: null,
  };

  function heldOpenVsx(answer: (query: string, offset: number) => Pick<OpenVsxSearch, "results" | "nextOffset" | "fallback">) {
    const asked: { query: string; offset?: number; answered?: boolean; answer: () => void }[] = [];
    const client: OpenVsxClient = {
      search: vi.fn(
        (query: string, opts?: { offset?: number }) =>
          new Promise<OpenVsxSearch>((done) => {
            asked.push({ query, offset: opts?.offset, answer: () => done({ query, offset: opts?.offset ?? 0, ...answer(query, opts?.offset ?? 0) }) });
          }),
      ),
      install: vi.fn(),
    };
    const answerLast = async (query: string) => {
      await waitFor(() => expect([asked.at(-1)?.query, asked.at(-1)?.answered]).toEqual([query, undefined]));
      const last = asked.at(-1)!;
      last.answered = true;
      await act(async () => last.answer());
      await waitFor(() => expect(screen.getByRole("status")).not.toHaveTextContent("Searching…"));
    };
    return { client, asked, answerLast };
  }

  const byName = (query: string) => {
    const q = query.toLowerCase();
    if (q.length <= 3) return { results: [CATPPUCCIN, EXT], nextOffset: 16, fallback: false };
    const plain = [CATPPUCCIN, EXT].filter((x) => x.displayName.toLowerCase().includes(q));
    if (plain.length > 0) return { results: plain, nextOffset: 16, fallback: false };
    const near = [CATPPUCCIN, EXT].filter((x) => nearMatch(q, x));
    return { results: near, nextOffset: null, fallback: near.length > 0 };
  };

  it(
    "keeps Catppuccin on screen through every keystroke of a misspelled name, and labels the closest matches",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes();
      const { client: ovsx, answerLast } = heldOpenVsx(byName);
      mount(client, ovsx);
      const box = screen.getByRole("searchbox", { name: "Search Open VSX themes" });
      const install = () => screen.queryByRole("button", { name: "Install Catppuccin for VSCode" });
      await user.type(box, "cat");
      await answerLast("cat");
      expect(install()).toBeVisible();
      expect(screen.getByRole("button", { name: "Install Acme Night" })).toBeVisible();
      expect(screen.getByRole("button", { name: "More results" })).toBeVisible();
      const gaps: string[] = [];
      const watch = new MutationObserver(() => {
        if (!install()) gaps.push(box.getAttribute("value") ?? "");
        if (screen.queryByText(/No theme extension matches/)) gaps.push(`empty at ${box.getAttribute("value")}`);
      });
      watch.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
      for (const [typed, now] of [
        ["p", "catp"],
        ["u", "catpu"],
        ["cc", "catpucc"],
        ["i", "catpucci"],
      ] as const) {
        await user.type(box, typed);
        expect(install()).toBeVisible();
        expect(screen.queryByRole("button", { name: "Install Acme Night" })).toBeNull();
        expect(screen.getByRole("status")).toHaveTextContent("Searching…");
        expect(screen.getByRole("list", { name: "Open VSX themes" })).toHaveAttribute("aria-busy", "true");
        expect(screen.queryByRole("button", { name: "More results" })).toBeNull();
        await answerLast(now);
        expect(install()).toBeVisible();
        expect(screen.getByRole("list", { name: "Open VSX themes" })).toHaveAttribute("aria-busy", "false");
        if (now === "catp") expect(screen.queryByText("Closest matches")).toBeNull();
        else {
          expect(screen.getByText("Closest matches")).toBeVisible();
          expect(screen.getByRole("list", { name: "Open VSX themes" })).toHaveAccessibleDescription("Closest matches");
          expect(screen.queryByRole("button", { name: "More results" })).toBeNull();
        }
      }
      watch.disconnect();
      expect(gaps).toEqual([]);
    },
    TIMEOUT,
  );

  it(
    "drops the kept results that stop matching and says nothing matches only once the search settles",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes();
      const { client: ovsx, answerLast } = heldOpenVsx(byName);
      mount(client, ovsx);
      const box = screen.getByRole("searchbox", { name: "Search Open VSX themes" });
      await user.type(box, "acme");
      await answerLast("acme");
      expect(screen.getByRole("button", { name: "Install Acme Night" })).toBeVisible();
      await user.tripleClick(box);
      await user.keyboard("zzzzqqqq");
      expect(screen.queryByRole("button", { name: "Install Acme Night" })).toBeNull();
      expect(screen.queryByText(/No theme extension matches/)).toBeNull();
      expect(screen.getByRole("status")).toHaveTextContent("Searching…");
      await answerLast("zzzzqqqq");
      expect(screen.getByRole("status")).toHaveTextContent("No theme extension matches “zzzzqqqq”.");
      expect(screen.queryByText("Closest matches")).toBeNull();
      expect(screen.queryByRole("list", { name: "Open VSX themes" })).toBeNull();
    },
    TIMEOUT,
  );

  it(
    "hides More results while the answered query searches again",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes();
      const { client: ovsx, answerLast } = heldOpenVsx(byName);
      mount(client, ovsx);
      const box = screen.getByRole("searchbox", { name: "Search Open VSX themes" });
      await user.type(box, "acme");
      await answerLast("acme");
      expect(screen.getByRole("button", { name: "More results" })).toBeVisible();
      await user.type(box, "x");
      await user.keyboard("{Backspace}");
      expect(screen.getByRole("button", { name: "Install Acme Night" })).toBeVisible();
      expect(screen.getByRole("list", { name: "Open VSX themes" })).toHaveAttribute("aria-busy", "true");
      expect(screen.queryByRole("button", { name: "More results" })).toBeNull();
      await answerLast("acme");
      expect(screen.getByRole("button", { name: "More results" })).toBeVisible();
    },
    TIMEOUT,
  );

  it(
    "moves focus to the search box when the answer drops the row that had it",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes();
      const { client: ovsx, answerLast } = heldOpenVsx((query) => ({ results: query === "cat" ? [CATPPUCCIN, EXT] : [], nextOffset: null, fallback: false }));
      mount(client, ovsx);
      const box = screen.getByRole("searchbox", { name: "Search Open VSX themes" });
      await user.type(box, "cat");
      await answerLast("cat");
      await user.type(box, "p");
      const install = screen.getByRole("button", { name: "Install Catppuccin for VSCode" });
      act(() => install.focus());
      expect(install).toHaveFocus();
      await answerLast("catp");
      expect(screen.queryByRole("button", { name: "Install Catppuccin for VSCode" })).toBeNull();
      expect(box).toHaveFocus();
    },
    TIMEOUT,
  );

  it(
    "loads more only for the query that settled, and appends the next page",
    async () => {
      const user = userEvent.setup();
      const { client } = fakeThemes();
      const { client: ovsx, asked, answerLast } = heldOpenVsx((_query, offset) => (offset === 0 ? { results: [EXT], nextOffset: 16, fallback: false } : { results: [CATPPUCCIN], nextOffset: null, fallback: false }));
      mount(client, ovsx);
      const box = screen.getByRole("searchbox", { name: "Search Open VSX themes" });
      await user.type(box, "acme");
      await answerLast("acme");
      await user.click(screen.getByRole("button", { name: "More results" }));
      expect(asked.at(-1)).toMatchObject({ query: "acme", offset: 16 });
      await act(async () => asked.at(-1)!.answer());
      expect(await screen.findByRole("button", { name: "Install Catppuccin for VSCode" })).toBeVisible();
      expect(screen.getByRole("button", { name: "Install Acme Night" })).toBeVisible();
    },
    TIMEOUT,
  );

  it("shows a refused install by its kind", async () => {
    const user = userEvent.setup();
    const { client, saves } = fakeThemes();
    mount(client, fakeOpenVsx([], new ApiError("http", "the license GPL-3.0 is not on the allowlist", 422)));
    await user.type(screen.getByRole("searchbox", { name: "Search Open VSX themes" }), "acme");
    await user.click(await screen.findByRole("button", { name: "Install Acme Night" }, { timeout: 2000 }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Refused: the license GPL-3.0 is not on the allowlist");
    expect(saves).toEqual([]);
  });
});
