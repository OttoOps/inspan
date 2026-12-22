import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { SettingsView } from "../api/generated/SettingsView";
import { renderWithStore } from "../shell/harness";
import { OPT_NULL, type JsonObj } from "./conf";
import type { ModelPickersProps } from "./ModelPickers";
import { SettingsDialog } from "./SettingsDialog";
import { SettingsProvider, useSettings } from "./SettingsProvider";
import { usePrefs } from "../shell/usePrefs";
import { PREF_KEYS, type Prefs, type PrefStorage } from "../theme/prefs";
import { PrefsContext } from "../theme/PrefsContext";
import { memoryStorage } from "../shell/harness";
import type { ReactNode } from "react";

vi.mock("./ModelPickers", () => ({
  ModelPickers: (p: ModelPickersProps) => (
    <div data-testid="pickers" data-focus={p.focus ?? ""} data-held={String(p.askHeld)}>
      <button type="button" onClick={() => p.onAskSaving?.()}>
        Ask saving
      </button>
    </div>
  ),
}));

vi.mock("./WorkflowSlots", () => ({
  WorkflowSlots: ({ active }: { active: boolean }) => <div data-testid="workflow" data-active={String(active)} />,
}));

const PATH = "/home/me/.config/inspan/config.json";
const DEFAULTS: JsonObj = {
  board: { feed: 200, undoSecs: 5, runtimeMode: null, openLinks: "desktop", layout: "dispatch", remote: { mode: "off", origin: null, allowUsers: [], requirePairing: false, settingsUsers: [] } },
  maxTicketsTotal: 6,
  maxConcurrentRuns: 4,
  link: { down: 10, miss: 3, stall: 30 },
  wake: ["event", "gate"],
  deny: [],
  upstreams: [],
};

function view(file: JsonObj = {}, over: Partial<SettingsView> = {}): SettingsView {
  return { path: PATH, revision: "r1", file, values: {}, defaults: DEFAULTS, running: {}, restart: [], errors: [], ...over };
}

function Opener() {
  const s = useSettings();
  return (
    <>
      <button type="button" onClick={(e) => s.show(null, e.currentTarget)}>
        Open settings
      </button>
      <button type="button" onClick={(e) => s.show("ask", e.currentTarget)}>
        Edit ask model
      </button>
      <span data-testid="access">{s.access}</span>
    </>
  );
}

const PLAIN: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false };

function PrefsHost({ initial, storage, themes, children }: { initial: Prefs; storage: PrefStorage | null; themes?: () => void; children: ReactNode }) {
  const [prefs, setPrefs] = usePrefs(initial, storage);
  const s = useSettings();
  const openThemes = themes
    ? () => {
        s.close();
        themes();
      }
    : undefined;
  return <PrefsContext.Provider value={{ prefs, setPrefs, openThemes }}>{children}</PrefsContext.Provider>;
}

function renderDialog(api: Partial<BoardApi> = {}, loopback = true, prefs: { initial?: Prefs; storage?: PrefStorage | null; themes?: () => void } = {}) {
  const settings = vi.fn(async () => view());
  const saveSettings = vi.fn(async () => ({ revision: "r2", restart: [], warnings: [] }));
  const out = renderWithStore(
    <SettingsProvider loopback={loopback}>
      <PrefsHost initial={prefs.initial ?? PLAIN} storage={prefs.storage ?? null} themes={prefs.themes}>
        <Opener />
        <SettingsDialog />
      </PrefsHost>
    </SettingsProvider>,
    { api: { settings, saveSettings, ...api } },
  );
  return { ...out, settings: (api.settings ?? settings) as ReturnType<typeof vi.fn>, saveSettings: (api.saveSettings ?? saveSettings) as ReturnType<typeof vi.fn> };
}

async function openDialog(user: ReturnType<typeof userEvent.setup>, name = "Open settings") {
  await user.click(screen.getByRole("button", { name }));
  return screen.getByRole("dialog", { name: "Settings" });
}

async function loaded() {
  await screen.findByTitle(PATH);
}

const feed = () => screen.getByLabelText("Activity feed") as HTMLInputElement;

async function editFeed(user: ReturnType<typeof userEvent.setup>, value: string) {
  await user.click(screen.getByRole("tab", { name: /^Board/ }));
  await user.clear(feed());
  await user.type(feed(), value);
}

afterEach(() => {
  vi.useRealTimers();
});

it("preserves an unrecognized layout alongside the supported options", async () => {
  const user = userEvent.setup();
  const settings = vi.fn(async () => view({ board: { layout: "future-layout" } }));
  const { saveSettings } = renderDialog({ settings });
  await openDialog(user);
  await loaded();
  await user.click(screen.getByRole("tab", { name: "Board" }));
  const layout = screen.getByRole("combobox", { name: "Default layout" });
  expect(layout).toHaveValue("future-layout");
  expect(within(layout).getByRole("option", { name: "future-layout (current value)" })).toBeVisible();
  await editFeed(user, "42");
  await user.click(screen.getByRole("button", { name: "Save settings" }));
  await waitFor(() => expect(saveSettings).toHaveBeenCalledWith(expect.objectContaining({
    file: { board: { layout: "future-layout", feed: 42 } },
  })));
});

describe("SettingsDialog Decisions section", () => {
  const DEC_DEFAULTS: JsonObj = { ...DEFAULTS, typesafe: { enabled: false, sandbox: false }, decisions: { activity: false, ask: false, launch: false, glance: false } };

  async function provider(user: ReturnType<typeof userEvent.setup>, file: JsonObj) {
    const { saveSettings } = renderDialog({ settings: vi.fn(async () => view(file, { defaults: DEC_DEFAULTS })) });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^Decisions/ }));
    return { saveSettings, select: screen.getByLabelText("Provider") as HTMLSelectElement };
  }

  async function sent(user: ReturnType<typeof userEvent.setup>, saveSettings: ReturnType<typeof vi.fn>) {
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(saveSettings).toHaveBeenCalledTimes(1));
    return (saveSettings.mock.calls[0] as unknown as [{ file: JsonObj }])[0].file;
  }

  it("offers off, hosted and local, starts a fresh file following TypeSafe (off), and saves the pick", async () => {
    const user = userEvent.setup();
    const { saveSettings, select } = await provider(user, {});
    expect([...select.options].map((o) => o.value)).toEqual([OPT_NULL, "off", "typesafe", "unridden"]);
    expect(select.selectedOptions[0]?.textContent).toBe("Follow TypeSafe (now Off) (default)");
    expect(screen.getByText(/never falls back to TypeSafe/)).toBeVisible();
    await user.selectOptions(select, "unridden");
    expect((await sent(user, saveSettings)).decisions).toEqual({ provider: "unridden" });
  });

  it("keeps an explicit Off while TypeSafe is disabled, so turning TypeSafe on later can't switch the board to hosted", async () => {
    const user = userEvent.setup();
    const { saveSettings, select } = await provider(user, {});
    await user.selectOptions(select, "off");
    expect((await sent(user, saveSettings)).decisions).toEqual({ provider: "off" });
  });

  it("follows the TypeSafe switch while unset, so an upgrade keeps hosted decisions", async () => {
    const user = userEvent.setup();
    const { saveSettings, select } = await provider(user, { typesafe: { enabled: true } });
    expect(select.selectedOptions[0]?.textContent).toBe("Follow TypeSafe (now Hosted) (default)");
    await user.selectOptions(select, "off");
    const file = await sent(user, saveSettings);
    expect(file.decisions).toEqual({ provider: "off" });
    expect(file.typesafe).toEqual({ enabled: true });
  });

  it("shows the provider an unset file follows under every key", async () => {
    const user = userEvent.setup();
    renderDialog({ settings: vi.fn(async () => view({ typesafe: { enabled: true } }, { defaults: DEC_DEFAULTS })) });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^All keys/ }));
    await user.click(screen.getByText("Every key, with defaults"));
    const shown = JSON.parse(screen.getByLabelText("Every key, with defaults").textContent ?? "") as JsonObj;
    expect(shown.decisions).toEqual({ provider: "typesafe", activity: false, ask: false, launch: false, glance: false });
  });

  it("returns a set provider to following TypeSafe", async () => {
    const user = userEvent.setup();
    const { saveSettings, select } = await provider(user, { decisions: { provider: "unridden" } });
    expect(select.value).toBe("unridden");
    await user.selectOptions(select, OPT_NULL);
    expect((await sent(user, saveSettings)).decisions).toEqual({ provider: null });
  });

  it("shows the local install when Local is picked with nothing installed, and touches nothing hosted", async () => {
    const user = userEvent.setup();
    const typesafeKey = vi.fn();
    const putTypesafeKey = vi.fn();
    const clearTypesafeKey = vi.fn();
    const testTypesafeKey = vi.fn();
    const unridden = vi.fn(async () => ({
      machine: "acme-desktop",
      platform: "linux-x64",
      supported: true,
      refused: null,
      folder: "/srv/inspan/unridden",
      version: "0.4.0",
      flavor: "cpu" as const,
      free: null,
      memory: null,
      runtime: null,
      active: null,
      models: [],
      job: null,
      removable: false,
      buildsRuntime: true,
      server: "linked" as const,
    }));
    const unriddenWorker = vi.fn(async () => ({ state: "unavailable" as const, reason: "Sidepull is not installed", model: null, weights: null, device: null, pid: null, limits: null }));
    renderDialog({ settings: vi.fn(async () => view({}, { defaults: DEC_DEFAULTS })), typesafeKey, putTypesafeKey, clearTypesafeKey, testTypesafeKey, unridden, unriddenWorker });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^Decisions/ }));
    expect(screen.queryByRole("heading", { name: "Local model (Sidepull)" })).toBeNull();
    await user.selectOptions(screen.getByLabelText("Provider"), "unridden");
    expect(await screen.findByRole("heading", { name: "Local model (Sidepull)" })).toBeVisible();
    await waitFor(() => expect(document.getElementById("unridden-state")?.textContent).toBe("No model installed."));
    expect(document.getElementById("unridden-machine")?.textContent).toMatch(/acme-desktop/);
    for (const hosted of [typesafeKey, putTypesafeKey, clearTypesafeKey, testTypesafeKey]) expect(hosted).not.toHaveBeenCalled();
  });

  it("shows which inactive features will start with the provider", async () => {
    const user = userEvent.setup();
    const { select } = await provider(user, { decisions: { activity: true, ask: true } });
    expect(screen.getByText("Activity, Ask · Inactive")).toBeVisible();
    const activity = screen.getByLabelText("Label current activity");
    expect(activity).not.toBeVisible();
    await user.selectOptions(select, "unridden");
    expect(activity).toBeVisible();
    expect(activity).toBeChecked();
    expect(screen.getByText("Activity, Ask")).toBeVisible();
    await user.selectOptions(select, "off");
    expect(screen.getByText("Activity, Ask · Inactive")).toBeVisible();
  });

  it("saves the default-off activity labeling opt-in", async () => {
    const user = userEvent.setup();
    const { saveSettings } = await provider(user, {});
    await user.click(screen.getByText("What the model can do"));
    const toggle = screen.getByLabelText("Label current activity") as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    expect(screen.getByText(/Hosted can charge for past notes/)).toBeVisible();
    await user.click(screen.getByText("What gets sent and billed"));
    expect(screen.getByText(/Hosted can bill for each eligible note without a saved decision for the selected model version and rubric/)).toBeVisible();
    await user.click(toggle);
    expect((await sent(user, saveSettings)).decisions).toEqual({ activity: true });
  });

  it("saves the default-off Glance opt-in apart from activity labels", async () => {
    const user = userEvent.setup();
    const { saveSettings } = await provider(user, {});
    expect(screen.getByText("Activity, replies, Ask, Launch and Glance · All off")).toBeVisible();
    await user.click(screen.getByText("What the model can do"));
    const toggle = screen.getByLabelText("Judge titles and asks for Glance") as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    await user.click(screen.getByText("What Glance sends"));
    expect(screen.getByText(/Each request holds one title or one card's short ask/)).toBeVisible();
    await user.click(toggle);
    expect(screen.getByLabelText("Label current activity")).not.toBeChecked();
    expect((await sent(user, saveSettings)).decisions).toEqual({ glance: true });
  });

  it("saves the default-off card reply check opt-in", async () => {
    const user = userEvent.setup();
    const { saveSettings } = await provider(user, {});
    await user.click(screen.getByText("What the model can do"));
    const toggle = screen.getByLabelText("Check ambiguous card replies") as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    await user.click(toggle);
    expect((await sent(user, saveSettings)).decisions).toEqual({ replies: true });
  });

  it("saves the default-off local Ask answers opt-in", async () => {
    const user = userEvent.setup();
    const { saveSettings } = await provider(user, {});
    await user.click(screen.getByText("What the model can do"));
    const toggle = screen.getByLabelText("Answer common Ask questions on the board") as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    expect(screen.getByText(/Only the question goes to the provider/)).toBeVisible();
    await user.click(toggle);
    expect((await sent(user, saveSettings)).decisions).toEqual({ ask: true });
  });

  it("saves the default-off Launch suggestion opt-in", async () => {
    const user = userEvent.setup();
    const { saveSettings } = await provider(user, {});
    await user.click(screen.getByText("What the model can do"));
    const toggle = screen.getByLabelText("Suggest Launch projects") as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    await user.click(toggle);
    expect((await sent(user, saveSettings)).decisions).toEqual({ launch: true });
  });
});

describe("SettingsDialog TypeSafe section", () => {
  const TS_DEFAULTS: JsonObj = { ...DEFAULTS, typesafe: { enabled: false, sandbox: false, apiKey: null, model: "jev-1.16.0", baseUrl: "https://api.typesafe.ai", timeoutSecs: 30 } };

  it("edits the opt-in fields through the settings save and holds the key while they are unsaved", async () => {
    const user = userEvent.setup();
    const settings = vi.fn(async () => view({}, { defaults: TS_DEFAULTS }));
    const { saveSettings } = renderDialog({ settings });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^TypeSafe/ }));
    expect(screen.getByText(/content leaves this machine/)).toBeVisible();
    await user.click(screen.getByText("Model and requests"));
    const region = screen.getByLabelText("Region") as HTMLSelectElement;
    expect(region).toBeVisible();
    expect([...region.options].map((o) => o.value)).toEqual(expect.arrayContaining(["https://api.typesafe.ai", "https://api.us.typesafe.ai"]));
    const key = (await screen.findByLabelText("API key", { selector: "input" })) as HTMLInputElement;
    await waitFor(() => expect(key).toBeEnabled());
    await user.click(screen.getByLabelText("Enabled"));
    await user.selectOptions(region, "https://api.us.typesafe.ai");
    expect(key).toBeDisabled();
    expect(screen.getByText("Save or discard your other changes before you change the key.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(saveSettings).toHaveBeenCalledTimes(1));
    const sent = (saveSettings.mock.calls[0] as unknown as [{ file: JsonObj }])[0].file;
    expect(sent.typesafe).toEqual({ enabled: true, baseUrl: "https://api.us.typesafe.ai" });
  });

  it("distinguishes configured agent access and review findings from active use", async () => {
    const user = userEvent.setup();
    const file = { typesafe: { enabled: false, sandbox: true, reviewDuplicates: ["acme/widgets"] } };
    renderDialog({ settings: vi.fn(async () => view(file, { defaults: TS_DEFAULTS })) });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^TypeSafe/ }));
    const summary = screen.getByText("Agent access & review findings").closest("summary")!;
    expect(summary).toHaveTextContent("Inactive while TypeSafe is off");
    expect(summary).not.toHaveTextContent("Agents allowed");
    await user.click(screen.getByLabelText("Enabled"));
    expect(summary).toHaveTextContent("Agents allowed · 1 repository");
    await user.click(screen.getByLabelText("Enabled"));
    expect(summary).toHaveTextContent("Inactive while TypeSafe is off");
    await user.click(summary);
    expect(screen.getByLabelText("Agent access")).toBeChecked();
    expect(screen.getByLabelText("Duplicate review findings")).toHaveValue("acme/widgets");
  });

  it("saves agent access as its own switch", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog({ settings: vi.fn(async () => view({}, { defaults: TS_DEFAULTS })) });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^TypeSafe/ }));
    await user.click(screen.getByText("Agent access & review findings"));
    expect(screen.getByText(/call typesafe\.ask, billed to this key/)).toBeVisible();
    await user.click(screen.getByLabelText("Agent access"));
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(saveSettings).toHaveBeenCalledTimes(1));
    const sent = (saveSettings.mock.calls[0] as unknown as [{ file: JsonObj }])[0].file;
    expect(sent.typesafe).toEqual({ sandbox: true });
  });

  it("locks the form while the key saves and reloads the file after", async () => {
    const user = userEvent.setup();
    let release = () => {};
    const putTypesafeKey = vi.fn(
      () =>
        new Promise<{ state: "set"; source: "managed"; editable: boolean; enabled: boolean; problem: null }>((done) => {
          release = () => done({ state: "set", source: "managed", editable: true, enabled: false, problem: null });
        }),
    );
    const { settings } = renderDialog({ putTypesafeKey, settings: vi.fn(async () => view({}, { defaults: TS_DEFAULTS })) });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: /^TypeSafe/ }));
    const key = (await screen.findByLabelText("API key", { selector: "input" })) as HTMLInputElement;
    await waitFor(() => expect(key).toBeEnabled());
    await user.type(key, "tsk-SYNTHETIC-MARKER-1216");
    await user.click(screen.getByRole("button", { name: "Save key" }));
    expect(document.getElementById("settings-status")?.textContent).toMatch(/Saving the TypeSafe key/);
    const loads = settings.mock.calls.length;
    await act(async () => release());
    await waitFor(() => expect(settings.mock.calls.length).toBeGreaterThan(loads));
    expect(document.body.innerHTML).not.toContain("tsk-SYNTHETIC-MARKER-1216");
  });
});

describe("SettingsDialog modes", () => {
  it("opens the full dialog on Overview with every section, loading the settings each time it opens", async () => {
    const user = userEvent.setup();
    const { settings } = renderDialog();
    const dlg = await openDialog(user);
    await loaded();
    expect(dlg).toHaveAttribute("open");
    const tabs = within(dlg).getAllByRole("tab");
    expect(tabs.map((t) => t.textContent)).toEqual([
      "Overview",
      "This browser",
      "Themes",
      "Board",
      "Access & pairing",
      "Launches",
      "Workflow",
      "Flow queue",
      "Pools",
      "Messages & nudges",
      "Decisions & provider",
      "TypeSafe & API key",
      "Components & updates",
      "Runtime",
      "Tools & upstreams",
      "All keys (JSON)",
    ]);
    const overview = screen.getByRole("tab", { name: "Overview" });
    expect(overview).toHaveAttribute("aria-selected", "true");
    expect(overview).toHaveFocus();
    expect(screen.getByRole("button", { name: "Undo window 5 seconds" })).toBeVisible();
    expect(screen.queryByLabelText("Launch permissions")).toBeNull();
    const launches = screen.getByRole("tab", { name: "Launches" });
    await user.click(launches);
    expect(launches).toHaveAttribute("aria-selected", "true");
    expect(launches).toHaveFocus();
    expect(screen.getByTestId("pickers")).toHaveAttribute("data-focus", "");
    expect(screen.getByLabelText("Launch permissions")).toHaveValue("\u0001null");
    expect(screen.queryByRole("button", { name: "Save settings" })).toBeNull();
    expect(settings).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(dlg).not.toHaveAttribute("open");
    expect(screen.getByRole("button", { name: "Open settings" })).toHaveFocus();
    await openDialog(user);
    await waitFor(() => expect(settings).toHaveBeenCalledTimes(2));
    expect(screen.getByRole("tab", { name: "Overview" })).toHaveFocus();
  });

  it("explains the selected permissions and saves them outside the model editors", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Launches" }));
    const mode = screen.getByLabelText("Launch permissions");
    expect(mode).toHaveAccessibleDescription(/T3 chooses the permissions/);
    await user.selectOptions(mode, "full-access");
    expect(mode).toHaveAccessibleDescription(/without approval/);
    await user.selectOptions(mode, "auto");
    expect(mode).toHaveAccessibleDescription(/reviews actions automatically/);
    await user.selectOptions(mode, "approval-required");
    expect(mode).toHaveAccessibleDescription(/Expect approval requests/);
    await user.click(screen.getByRole("button", { name: "Choose when Flow launches issues" }));
    expect(screen.getByRole("radio", { name: "Off" })).toHaveFocus();
    await user.click(screen.getByRole("tab", { name: "Launches" }));
    expect(screen.getByLabelText("Launch permissions")).toHaveValue("approval-required");
    expect(saveSettings).not.toHaveBeenCalled();
    expect(screen.getByRole("status")).toHaveTextContent(/Unsaved changes.*Launch permissions/);
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(saveSettings).toHaveBeenCalledWith({ revision: "r1", file: { board: { runtimeMode: "approval-required" } } });
  });

  it("opens on Launches with the asked picker focused", async () => {
    const user = userEvent.setup();
    renderDialog();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(screen.getByRole("tab", { name: "Runtime" }));
    await user.keyboard("{Escape}");
    await openDialog(user, "Edit ask model");
    expect(screen.getByRole("tab", { name: "Launches" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByTestId("pickers")).toHaveAttribute("data-focus", "ask");
  });

  it("shows only the model pickers to a client that can't use the settings file", async () => {
    const user = userEvent.setup();
    const settings = vi.fn(async () => Promise.reject(new ApiError("auth", "board settings are only allowed from loopback", 403, { error: "board settings are only allowed from loopback" })));
    const { emit } = renderDialog({ settings }, false);
    await emit();
    await waitFor(() => expect(screen.getByTestId("access")).toHaveTextContent("models"));
    const dlg = await openDialog(user);
    expect(dlg).toHaveClass("models-only");
    expect(within(dlg).getByTestId("pickers")).toHaveAttribute("data-focus", "ticket");
    expect(within(dlg).queryByRole("tablist")).toBeNull();
    expect(within(dlg).queryByText("Change the board default")).toBeNull();
    expect(within(dlg).queryByRole("combobox", { name: "Search settings" })).toBeNull();
    expect(within(dlg).queryByRole("button", { name: "Save settings" })).toBeNull();
    expect(within(dlg).queryByRole("button", { name: "Discard changes" })).toBeNull();
    expect(settings).toHaveBeenCalledTimes(1);
    await user.keyboard("{Escape}");
    expect(dlg).not.toHaveAttribute("open");
  });
});

describe("SettingsDialog, this browser", () => {
  it("sets density and layout in this browser without touching the settings draft", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    const { saveSettings } = renderDialog({}, true, { storage });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "This browser" }));
    const panel = screen.getByRole("tabpanel", { name: "This browser" });
    await user.click(within(panel).getByRole("switch", { name: "Compact rows" }));
    expect(document.documentElement.dataset.density).toBe("compact");
    expect(storage.data.get(PREF_KEYS.density)).toBe("compact");
    const layout = within(panel).getByRole("combobox", { name: "Layout" });
    expect(layout).toHaveValue("");
    await user.selectOptions(layout, "workspace");
    expect(storage.data.get(PREF_KEYS.skin)).toBe("workspace");
    expect(within(panel).getByText(/^This browser keeps Workspace/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Save settings" })).toBeNull();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("sets the mode in this browser and opens the theme picker from Appearance", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    const themes = vi.fn();
    renderDialog({}, true, { storage, themes });
    const dlg = await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "This browser" }));
    const panel = screen.getByRole("tabpanel", { name: "This browser" });
    const mode = within(panel).getByRole("group", { name: "Mode" });
    expect(within(mode).getByRole("radio", { name: "Dark" })).toBeChecked();
    await user.click(within(mode).getByRole("radio", { name: "System" }));
    expect(storage.data.get(PREF_KEYS.theme)).toBe("system");
    expect(within(mode).getByRole("radio", { name: "System" })).toBeChecked();
    await user.click(within(panel).getByRole("button", { name: "Choose themes…" }));
    expect(themes).toHaveBeenCalledTimes(1);
    expect(dlg).not.toHaveAttribute("open");
  });

  it("asks before Choose themes drops unsaved changes", async () => {
    const user = userEvent.setup();
    const themes = vi.fn();
    renderDialog({}, true, { themes });
    const dlg = await openDialog(user);
    await loaded();
    await editFeed(user, "42");
    await user.click(screen.getByRole("tab", { name: "This browser" }));
    const choose = within(screen.getByRole("tabpanel", { name: "This browser" })).getByRole("button", { name: "Choose themes…" });
    await user.click(choose);
    expect(screen.getByRole("group", { name: "Discard your unsaved changes?" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Keep editing" }));
    expect(themes).not.toHaveBeenCalled();
    expect(dlg).toHaveAttribute("open");
    await user.click(screen.getByRole("button", { name: "Close" }));
    await user.click(screen.getByRole("button", { name: "Discard and close" }));
    expect(themes).not.toHaveBeenCalled();
    await openDialog(user);
    await editFeed(user, "43");
    await user.click(screen.getByRole("tab", { name: "This browser" }));
    await user.click(within(screen.getByRole("tabpanel", { name: "This browser" })).getByRole("button", { name: "Choose themes…" }));
    await user.click(screen.getByRole("button", { name: "Discard and close" }));
    expect(themes).toHaveBeenCalledTimes(1);
    expect(dlg).not.toHaveAttribute("open");
  });

  it("leaves Choose themes out where the board has no theme picker", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "This browser" }));
    const panel = screen.getByRole("tabpanel", { name: "This browser" });
    expect(within(panel).getByRole("group", { name: "Mode" })).toBeInTheDocument();
    expect(within(panel).queryByRole("button", { name: "Choose themes…" })).toBeNull();
  });

  it("shows a stored layout to a client that can't use the settings file, and clears it", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage({ [PREF_KEYS.skin]: "workspace" });
    const settings = vi.fn(async () => Promise.reject(new ApiError("auth", "board settings are only allowed from loopback", 403, { error: "board settings are only allowed from loopback" })));
    const { emit } = renderDialog({ settings }, false, { storage, initial: { ...PLAIN, skin: "workspace", layout: "workspace" } });
    await emit();
    await waitFor(() => expect(screen.getByTestId("access")).toHaveTextContent("models"));
    const dlg = await openDialog(user);
    expect(dlg).toHaveClass("models-only");
    const group = within(dlg).getByRole("region", { name: "This browser" });
    const layout = within(group).getByRole("combobox", { name: "Layout" });
    expect(layout).toHaveValue("workspace");
    await user.selectOptions(layout, "Board default (Dispatch)");
    expect(layout).toHaveValue("");
    expect(storage.data.has(PREF_KEYS.skin)).toBe(false);
    expect(document.documentElement.dataset.layout).toBe("dispatch");
    await user.click(within(group).getByRole("switch", { name: "Compact rows" }));
    expect(storage.data.get(PREF_KEYS.density)).toBe("compact");
  });
  it.each([
    ["Open settings", "Layout"],
    ["Edit ask model", "Layout"],
    ["Open settings", "System"],
  ])("keeps This browser and its focused control when a slow access check grants the full dialog, opened from %s with %s focused", async (opener, control) => {
    const user = userEvent.setup();
    let grant: (v: SettingsView) => void = () => {};
    const settings = vi.fn(async () => view());
    settings.mockImplementationOnce(() => new Promise<SettingsView>((r) => (grant = r)));
    const { emit } = renderDialog({ settings }, false);
    await emit();
    const dlg = await openDialog(user, opener);
    expect(dlg).toHaveClass("models-only");
    const find = (scope: HTMLElement) => (control === "Layout" ? within(scope).getByRole("combobox", { name: "Layout" }) : within(scope).getByRole("radio", { name: control }));
    find(dlg).focus();
    await act(async () => grant(view()));
    await waitFor(() => expect(dlg).not.toHaveClass("models-only"));
    expect(screen.getByRole("tab", { name: "This browser" })).toHaveAttribute("aria-selected", "true");
    await waitFor(() => expect(find(screen.getByRole("tabpanel", { name: "This browser" }))).toHaveFocus());
  });
});

describe("SettingsDialog navigation", () => {
  it("finds the Flow limit by its old label", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    const search = screen.getByRole("combobox", { name: "Search settings" });
    await user.type(search, "max open tickets{Enter}");
    expect(screen.getByLabelText("Flow ticket limit")).toHaveFocus();
  });

  it("previews the launch limits, inheritance and mode before making a change", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Flow queue" }));
    expect(screen.getByText(/The queue is off/)).toBeVisible();
    const max = screen.getByLabelText("Flow ticket limit");
    const mode = within(screen.getByRole("group", { name: "Launch mode" }));
    await user.click(mode.getByRole("radio", { name: "Automatic" }));
    expect(max).toHaveAttribute("aria-invalid", "true");
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(max).toHaveFocus();
    expect(saveSettings).not.toHaveBeenCalled();
    await user.type(max, "2");
    expect(screen.getByText(/Launch ready issues without asking/)).toBeVisible();
    expect(screen.getByText(/Flow can use 2 of 6 tickets/)).toBeVisible();
    expect(screen.getByText("6 tickets total · 6 slots · Follows cap")).toBeVisible();
    await user.click(screen.getByText("Ticket cap & execution slots"));
    expect(screen.getByText(/Set between 2 and 6 slots/)).toBeVisible();
    await user.type(screen.getByLabelText("Execution slots"), "4");
    expect(screen.getByText("6 tickets total · 4 slots")).toBeVisible();
    await user.clear(max);
    await user.type(max, "6");
    expect(screen.getByText(/Both limits match. Use 6 slots/)).toBeVisible();
    await user.click(mode.getByRole("radio", { name: "Ask first" }));
    expect(screen.getByText(/Confirm individual issues first/)).toBeVisible();
    await user.click(mode.getByRole("radio", { name: "Off" }));
    expect(screen.getByText(/Keep the queue visible/)).toHaveTextContent("including those in runs");
    await user.clear(max);
    expect(screen.getByText(/The queue is off/)).toBeVisible();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("shows the effective Ask polling interval and preserves the configured zero", async () => {
    const user = userEvent.setup();
    renderDialog({ settings: vi.fn(async () => view({ board: { askPollSecs: 0 } })) });
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Board" }));
    const summary = screen.getByText("Ask timing").closest("summary")!;
    expect(summary).toHaveTextContent("1 s poll");
    await user.click(summary);
    const poll = screen.getByLabelText("Ask poll");
    expect(poll).toHaveValue(0);
    await user.clear(poll);
    await user.type(poll, "12");
    expect(summary).toHaveTextContent("12 s poll");
  });

  it("opens snooze instructions directly and keeps nudge timing separately searchable", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    const search = screen.getByRole("combobox", { name: "Search settings" });
    await user.type(search, "stop nudges{Enter}");
    expect(screen.getByText("Can I pause nudges?")).toHaveFocus();
    expect(screen.getByText(/choose a snooze time/)).toBeVisible();
    expect(screen.getByText(/choose a snooze time/)).toHaveTextContent("at least one minute");
    await user.type(search, "nudge interval{Enter}");
    expect(screen.getByLabelText("Nudge after")).toHaveFocus();
    await user.click(screen.getByText("Can I pause nudges?"));
    await user.type(search, "stop idle nudges{Enter}");
    expect(screen.getByText("Can I pause nudges?")).toHaveFocus();
    expect(screen.getByText(/choose a snooze time/)).toBeVisible();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("offers disabled upstream examples without inserting them in the file", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Tools & upstreams" }));
    const editor = screen.getByLabelText("Upstreams (JSON)");
    expect(editor).not.toBeVisible();
    await user.click(screen.getByText("MCP servers"));
    expect(editor).toBeVisible();
    const label = "Example servers (disabled)";
    await user.click(screen.getByText(label));
    const servers = JSON.parse(screen.getByLabelText(label).textContent ?? "");
    expect(servers).toMatchObject([
      { enabled: false, transport: "http", http: { headers: { Authorization: "Bearer ${env:DOCS_TOKEN}" } } },
      { enabled: false, transport: "stdio", stdio: { command: "my-mcp-server" } },
    ]);
    expect(editor).toHaveValue("[]");
    expect(screen.queryByRole("button", { name: "Save settings" })).toBeNull();
    expect(document.getElementById("settings-save")).toHaveAttribute("aria-disabled", "true");
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("switches sections by tab, arrow keys with wrapping, Home and End", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Board" }));
    expect(screen.getByRole("tabpanel", { name: "Board" })).toBeVisible();
    expect(feed()).toHaveValue(200);
    await user.keyboard("{ArrowUp}");
    expect(screen.getByRole("tab", { name: "Themes" })).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{ArrowUp}");
    expect(screen.getByRole("tab", { name: "This browser" })).toHaveFocus();
    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}");
    expect(screen.getByRole("tab", { name: "Access & pairing" })).toHaveFocus();
    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}");
    expect(screen.getByRole("tab", { name: "Flow queue" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tab", { name: "Flow queue" })).toHaveFocus();
    expect(screen.getByLabelText("Flow ticket limit")).toBeInTheDocument();
    await user.keyboard("{End}");
    expect(screen.getByRole("tab", { name: "All keys (JSON)" })).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("tab", { name: "Overview" })).toHaveFocus();
    await user.keyboard("{ArrowUp}");
    expect(screen.getByRole("tab", { name: "All keys (JSON)" })).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{Home}");
    expect(screen.getByRole("tab", { name: "Overview" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tab", { name: "Board" })).toHaveAttribute("tabindex", "-1");
  });

  it("finds controls by key and everyday language without changing or saving the draft", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    const search = screen.getByRole("combobox", { name: "Search settings" });
    await user.keyboard("/");
    expect(search).toHaveFocus();
    await user.keyboard("board.undoSecs{Enter}");
    expect(screen.getByLabelText("Undo window")).toHaveFocus();
    await editFeed(user, "42");
    await user.type(search, "concurrency");
    expect(screen.getByRole("option", { name: /Execution slots/ })).toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: /Execution slots/ }));
    expect(screen.getByLabelText("Execution slots")).toHaveFocus();
    expect(screen.getByRole("tab", { name: "Board" })).toHaveAccessibleDescription("Unsaved changes");
    expect(screen.getByRole("status")).toHaveTextContent(/Unsaved changes.*Board/);
    await user.type(search, "activity feed{Enter}");
    expect(feed()).toHaveFocus();
    expect(feed()).toHaveValue(42);
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("points a search for Glance to its control on Dispatch", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.type(screen.getByRole("combobox", { name: "Search settings" }), "glance{Enter}");
    const layout = screen.getByLabelText("Layout");
    expect(layout).toHaveFocus();
    expect(layout).toHaveAccessibleDescription(/open Dispatch and select Glance/);
  });

  it("finds the Glance judgments switch by its key and by what it does", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    const search = screen.getByRole("combobox", { name: "Search settings" });
    for (const query of ["decisions.glance", "short names", "judge titles"]) {
      await user.clear(search);
      await user.type(search, `${query}{Enter}`);
      expect(screen.getByLabelText("Judge titles and asks for Glance")).toHaveFocus();
    }
  });

  it("navigates search matches and dismisses search before closing the dialog", async () => {
    const user = userEvent.setup();
    renderDialog();
    const dialog = await openDialog(user);
    await loaded();
    const search = screen.getByRole("combobox", { name: "Search settings" });
    await user.type(search, "layout");
    const matches = within(screen.getByRole("listbox")).getAllByRole("option");
    expect(matches.length).toBeGreaterThan(1);
    await user.keyboard("{ArrowUp}");
    expect(matches.at(-1)).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{ArrowDown}{Enter}");
    expect(screen.getByLabelText("Layout")).toHaveFocus();
    await user.type(search, "nonsenseinput");
    expect(screen.getByText(/No matches/)).toBeVisible();
    await user.keyboard("{Escape}");
    expect(search).toHaveFocus();
    expect(search).toHaveValue("");
    expect(dialog).toHaveAttribute("open");
    await user.keyboard("{Escape}");
    expect(dialog).not.toHaveAttribute("open");
  });

  it("switches sections from the phone select", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.selectOptions(screen.getByRole("combobox", { name: "Settings section" }), "runtime");
    expect(screen.getByRole("tab", { name: "Runtime" })).toHaveAttribute("aria-selected", "true");
    const runs = screen.getByLabelText("Runs at once");
    expect(runs.closest(".conf-field")).toHaveTextContent("Needs restart");
  });

  it("offers automatic updates, off by default, and says the service restarts by itself", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Runtime" }));
    const toggle = screen.getByLabelText("Install new releases automatically");
    expect(toggle).not.toBeChecked();
    expect(toggle.closest(".conf-field")).toHaveTextContent("Inspan waits until no tool calls are running, then installs the release and restarts by itself.");
    await user.click(toggle);
    expect(toggle).toBeChecked();
  });

  it("keeps the workflow slots mounted while open and tells them when they show", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    expect(screen.getByTestId("workflow")).toHaveAttribute("data-active", "false");
    await user.click(screen.getByRole("tab", { name: "Workflow" }));
    expect(screen.getByTestId("workflow")).toHaveAttribute("data-active", "true");
    await user.click(screen.getByRole("tab", { name: "Pools" }));
    expect(screen.getByTestId("workflow")).toHaveAttribute("data-active", "false");
    await user.keyboard("{Escape}");
    expect(screen.queryByTestId("workflow")).toBeNull();
  });
});

describe("SettingsDialog loading", () => {
  it("says when the settings can't load and tries again", async () => {
    const user = userEvent.setup();
    const settings = vi.fn().mockRejectedValueOnce(new ApiError("http", "boom", 500)).mockResolvedValue(view());
    renderDialog({ settings });
    await openDialog(user);
    expect(await screen.findByText("Could not load settings.")).toBeInTheDocument();
    expect(screen.getByText("boom")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("Could not load settings: boom"));
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await loaded();
    expect(screen.queryByText("Could not load settings.")).toBeNull();
  });
});

describe("SettingsDialog fields", () => {
  it("keeps remote permissions separate from board defaults and writes the same service keys", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    await user.type(screen.getByRole("combobox", { name: "Search settings" }), "board.remote.mode{Enter}");
    const mode = within(screen.getByRole("group", { name: "Remote access mode" }));
    expect(mode.getByRole("radio", { name: "Off" })).toHaveFocus();
    expect(screen.getByText(/You can save them now for later/)).not.toBeVisible();
    await user.click(screen.getByText("Tailscale permissions"));
    expect(screen.getByText(/You can save them now for later/)).toBeVisible();
    await user.click(screen.getByText("Tailscale permissions"));
    await user.click(mode.getByRole("radio", { name: "Tailscale" }));
    expect(screen.getByText(/Only allowed logins with full access/)).toBeVisible();
    await user.type(screen.getByLabelText("Board origin"), "https://board.example.com");
    await user.click(screen.getByLabelText("Also require pairing"));
    await user.click(screen.getByRole("tab", { name: "Board" }));
    expect(screen.queryByRole("group", { name: "Remote access mode" })).toBeNull();
    expect(screen.getByRole("tab", { name: "Access & pairing" })).toHaveAccessibleDescription("Unsaved changes");
    expect(screen.getByRole("tab", { name: "Board" })).not.toHaveAccessibleDescription();
    expect(screen.getByRole("status")).toHaveTextContent("Needs a restart after you save: board.remote.");
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({
      revision: "r1",
      file: { board: { remote: { mode: "tailscale", origin: "https://board.example.com", requirePairing: true } } },
    }));
  });

  it("finds the idle release limit, shows its default and saves zero", async () => {
    const user = userEvent.setup();
    const file = { flow: { maxTickets: 2 } };
    const { saveSettings } = renderDialog({ settings: vi.fn(async () => view(file, { defaults: { ...DEFAULTS, flow: null } })) });
    await openDialog(user);
    await loaded();
    await user.type(screen.getByRole("combobox", { name: "Search settings" }), "idle slots{Enter}");
    const minutes = screen.getByRole("spinbutton", { name: "Release idle slots after" });
    expect(minutes).toHaveFocus();
    expect(minutes).toHaveValue(120);
    expect(minutes).toHaveAccessibleDescription(/even while it waits on you.*Use 0 to keep them/);
    await user.clear(minutes);
    await user.type(minutes, "0");
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({
      revision: "r1",
      file: { flow: { maxTickets: 2, idleReleaseMinutes: 0 } },
    }));
  });

  it("offers Reset for a field with a custom value and puts the default back", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await editFeed(user, "150");
    expect(feed()).toHaveValue(150);
    expect(screen.getByRole("status")).toHaveTextContent("Unsaved changes.");
    expect(screen.getByTestId("pickers")).toHaveAttribute("data-held", "true");
    const reset = screen.getByRole("button", { name: "Reset Activity feed to default" });
    await user.click(reset);
    expect(feed()).toHaveValue(200);
    expect(feed()).toHaveFocus();
    expect(screen.getByRole("status")).toHaveTextContent("");
  });

  it("keeps a typed value that isn't a number and holds the save on it", async () => {
    const user = userEvent.setup();
    const { saveSettings } = renderDialog();
    await openDialog(user);
    await loaded();
    await editFeed(user, "abc");
    const field = feed().closest(".conf-field") as HTMLElement;
    expect(within(field).getByText("Enter a number. Clear the field and type it again.")).toBeVisible();
    expect(feed()).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByRole("status")).toHaveTextContent("Fix 1 field before you save.");
    expect(screen.getByRole("tab", { name: /Board/ })).toHaveTextContent("1 error");
    await user.click(screen.getByRole("tab", { name: "Launches" }));
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(saveSettings).not.toHaveBeenCalled();
    expect(feed()).toHaveFocus();
  });

  it("refuses broken JSON in All keys and locks the other sections", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "All keys (JSON)" }));
    const file = screen.getByLabelText("The file");
    expect(file).toHaveValue("{}");
    fireEvent.input(file, { target: { value: "{" } });
    expect(within(file.closest(".conf-field") as HTMLElement).getByText(/^Not valid JSON: /)).toBeVisible();
    expect(screen.getByRole("status")).toHaveTextContent("Fix All keys (JSON) before you edit another section or save.");
    await user.click(screen.getByRole("tab", { name: "Board" }));
    expect(screen.getByRole("tabpanel", { name: "Board" }).querySelector(".conf-body")).toHaveAttribute("inert");
    await user.click(screen.getByRole("tab", { name: /All keys/ }));
    expect(screen.getByLabelText("The file")).toHaveValue("{");
    fireEvent.input(screen.getByLabelText("The file"), { target: { value: '{"board": {"feed": 9}}' } });
    await user.click(screen.getByRole("tab", { name: "Board" }));
    expect(feed()).toHaveValue(9);
  });
});

describe("SettingsDialog save", () => {
  it("PUTs the revision and the file, then reports a restart", async () => {
    const user = userEvent.setup();
    const settings = vi.fn().mockResolvedValueOnce(view()).mockResolvedValue(view({ board: { feed: 150 } }, { revision: "r2", restart: ["maxConcurrentRuns"] }));
    const saveSettings = vi.fn(async () => ({ revision: "r2", restart: ["maxConcurrentRuns"], warnings: [] }));
    renderDialog({ settings, saveSettings });
    await openDialog(user);
    await loaded();
    await editFeed(user, "150");
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(saveSettings).toHaveBeenCalledWith({ revision: "r1", file: { board: { feed: 150 } } });
    expect(screen.getByRole("status")).toHaveTextContent("Saved. Waiting for a restart: maxConcurrentRuns.");
    expect(await screen.findByText("Saved and waiting for a restart: maxConcurrentRuns.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Save settings" })).toBeNull();
    expect(document.getElementById("settings-save")).toHaveAttribute("aria-disabled", "true");
  });

  it("reveals a field rejected by the service and shows its error again when collapsed", async () => {
    const user = userEvent.setup();
    const field = "board.reconcileActiveMinutes";
    const message = "Check more often when queued than when idle.";
    const saveSettings = vi.fn(async () => {
      throw new ApiError("http", "invalid config", 422, { errors: [{ field, message }] });
    });
    renderDialog({ saveSettings });
    await openDialog(user);
    await loaded();
    await editFeed(user, "42");
    const input = screen.getByLabelText("PR check, merge queued");
    expect(input).not.toBeVisible();
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(input).toHaveFocus());
    expect(input).toBeVisible();
    expect(input).toHaveAccessibleDescription(expect.stringContaining(message));
    await user.click(screen.getByText("Pull request checks"));
    expect(input).not.toBeVisible();
    expect(screen.getByText("Needs attention")).toBeVisible();
    await user.click(screen.getByRole("button", { name: `${field}: ${message}` }));
    expect(input).toHaveFocus();
    expect(feed()).toHaveValue(42);
  });

  it("shows a 422's field errors on the field, flags its tab and goes to it", async () => {
    const user = userEvent.setup();
    const saveSettings = vi.fn(async () =>
      Promise.reject(new ApiError("http", "invalid config", 422, { error: "invalid config", errors: [{ field: "board.feed", message: "must be at least 1" }] })),
    );
    renderDialog({ saveSettings });
    await openDialog(user);
    await loaded();
    await editFeed(user, "7");
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(await screen.findByText("Not saved. The file is unchanged.")).toBeInTheDocument();
    const field = feed().closest(".conf-field") as HTMLElement;
    expect(within(field).getByText("must be at least 1")).toBeVisible();
    expect(screen.getByRole("tab", { name: /Board/ })).toHaveTextContent("1 error");
    expect(feed()).toHaveFocus();
    await user.click(screen.getByRole("tab", { name: "Flow queue" }));
    await user.click(screen.getByRole("button", { name: "board.feed: must be at least 1" }));
    expect(screen.getByRole("tab", { name: /Board/ })).toHaveAttribute("aria-selected", "true");
    expect(feed()).toHaveFocus();
  });

  it("stops on a 409 and offers to load the changed file", async () => {
    const user = userEvent.setup();
    const settings = vi.fn().mockResolvedValueOnce(view()).mockResolvedValue(view({ board: { feed: 300 } }, { revision: "r9" }));
    const saveSettings = vi.fn(async () => Promise.reject(new ApiError("http", "changed", 409)));
    renderDialog({ settings, saveSettings });
    await openDialog(user);
    await loaded();
    await editFeed(user, "7");
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(await screen.findByText("The file changed on disk since you opened it.")).toBeInTheDocument();
    expect(screen.getByText(/Your edits can't be saved over it\. Changed there: board\./)).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Not saved. The file changed on disk.");
    expect(screen.getByRole("button", { name: "Save settings" })).toHaveAttribute("aria-disabled", "true");
    await user.click(screen.getByRole("button", { name: "Discard my edits and load the file" }));
    await waitFor(() => expect(feed()).toHaveValue(300));
    expect(screen.queryByText("The file changed on disk since you opened it.")).toBeNull();
  });

  it("discards changes back to the file", async () => {
    const user = userEvent.setup();
    renderDialog();
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Board" }));
    expect(screen.queryByRole("button", { name: "Discard changes" })).toBeNull();
    expect(document.getElementById("settings-discard")).toHaveAttribute("aria-disabled", "true");
    await editFeed(user, "42");
    const discard = screen.getByRole("button", { name: "Discard changes" });
    expect(discard).not.toHaveAttribute("aria-disabled");
    await user.click(discard);
    expect(feed()).toHaveValue(200);
    expect(screen.getByRole("status")).toHaveTextContent("Changes discarded.");
    expect(discard).toHaveAttribute("aria-disabled", "true");
  });
});

describe("SettingsDialog closing", () => {
  it("asks before it drops unsaved changes", async () => {
    const user = userEvent.setup();
    renderDialog();
    const dlg = await openDialog(user);
    await loaded();
    await editFeed(user, "42");
    await user.keyboard("{Escape}");
    const confirm = screen.getByRole("group", { name: "Discard your unsaved changes?" });
    expect(confirm).toBeVisible();
    expect(screen.getByRole("button", { name: "Keep editing" })).toHaveFocus();
    expect(screen.getByRole("button", { name: "Save settings", hidden: true })).not.toBeVisible();
    await user.click(screen.getByRole("button", { name: "Keep editing" }));
    expect(confirm).not.toBeVisible();
    expect(feed()).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(confirm).toBeVisible();
    await user.keyboard("{Escape}");
    expect(confirm).not.toBeVisible();
    expect(dlg).toHaveAttribute("open");
    await user.click(screen.getByRole("button", { name: "Close" }));
    await user.click(screen.getByRole("button", { name: "Discard and close" }));
    expect(dlg).not.toHaveAttribute("open");
    await openDialog(user);
    await user.click(screen.getByRole("tab", { name: "Board" }));
    expect(feed()).toHaveValue(200);
    expect(screen.getByRole("status")).toHaveTextContent("");
  });

  it("closes on Escape when nothing changed and takes focus back to the opener", async () => {
    const user = userEvent.setup();
    renderDialog();
    const dlg = await openDialog(user);
    await loaded();
    await user.keyboard("{Escape}");
    expect(dlg).not.toHaveAttribute("open");
    expect(screen.getByRole("button", { name: "Open settings" })).toHaveFocus();
  });

  it("handles the dialog's cancel event like Escape", async () => {
    const user = userEvent.setup();
    renderDialog();
    const dlg = await openDialog(user);
    await loaded();
    await editFeed(user, "42");
    fireEvent(dlg, new Event("cancel", { cancelable: true }));
    expect(screen.getByRole("group", { name: "Discard your unsaved changes?" })).toBeVisible();
    expect(dlg).toHaveAttribute("open");
  });
});

describe("SettingsDialog pools", () => {
  const pools = { fast: { driver: "codex", model: "gpt-5", members: [{ instanceId: "codex-a" }] } };
  const models = vi.fn(async () => ({
    instanceLabels: { "codex-a": "Codex A" },
    providers: [{ id: "codex-a", driver: "codex", models: [{ id: "gpt-5", efforts: ["low", "high"] }] }],
  }));

  it("opens the right pool for a search result and keeps a reserve draft on return", async () => {
    const user = userEvent.setup();
    const file = { pools: { fast: pools.fast, spare: pools.fast } };
    const settingsPools = vi.fn(async () => ({ pools: [{ pool: "fast", members: [{ instanceId: "codex-a", state: "ready" }] }] }));
    const { saveSettings, store } = renderDialog({ settings: vi.fn(async () => view(file)), models, settingsPools });
    await act(() => store.refreshModels());
    await openDialog(user);
    await loaded();
    const search = screen.getByRole("combobox", { name: "Search settings" });
    await user.type(search, "spare reserve");
    await user.click(screen.getByRole("option", { name: /Reserve.*spare · Member 1/ }));
    const fast = screen.getByRole("region", { name: "fast" });
    const spare = () => screen.getByRole("region", { name: "spare" });
    await within(fast).findByText("1 of 1 ready");
    expect(fast.querySelector("details")).not.toHaveAttribute("open");
    expect(spare().querySelector("details")).toHaveAttribute("open");
    expect(within(spare()).getByLabelText("Reserve")).toHaveFocus();
    await user.keyboard("18");
    await user.click(screen.getByRole("tab", { name: "Board" }));
    await user.click(screen.getByRole("tab", { name: "Pools" }));
    expect(within(spare()).getByLabelText("Reserve")).toHaveValue(18);
    expect(spare().querySelector("details")).toHaveAttribute("open");
    await user.click(screen.getByRole("button", { name: "New pool" }));
    expect(screen.getByLabelText("New pool name")).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "Instance reserves" }));
    expect(screen.getByRole("heading", { name: "Instance reserves" })).toHaveFocus();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("renames a pool and sends the rename with the save", async () => {
    const user = userEvent.setup();
    const settings = vi.fn(async () => view({ pools }));
    const { saveSettings, store } = renderDialog({ settings, models });
    await act(() => store.refreshModels());
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Pools" }));
    await user.click(screen.getByRole("heading", { name: "fast" }));
    await user.click(screen.getByRole("button", { name: "Rename pool fast" }));
    const name = screen.getByRole("textbox", { name: "New name for pool fast" });
    expect(name).toHaveFocus();
    await user.clear(name);
    await user.click(screen.getByRole("button", { name: "Rename" }));
    expect(screen.getByText("Give the pool a name.")).toBeInTheDocument();
    await user.type(screen.getByRole("textbox", { name: "New name for pool fast" }), "quick");
    await user.click(screen.getByRole("button", { name: "Rename" }));
    expect(screen.getByRole("heading", { name: "quick" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Rename pool quick" })).toHaveFocus();
    expect(screen.getByRole("status")).toHaveTextContent("Pool fast renamed to quick. Save to apply, or discard changes to bring the old name back.");
    const before = models.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Save settings" }));
    expect(saveSettings).toHaveBeenCalledWith({ revision: "r1", file: { pools: { quick: pools.fast } }, renames: { fast: "quick" } });
    await waitFor(() => expect(models.mock.calls.length).toBeGreaterThan(before));
  });

  it("adds a pool with one empty member and offers the instances T3 lists", async () => {
    const user = userEvent.setup();
    const { store } = renderDialog({ models });
    await act(() => store.refreshModels());
    await openDialog(user);
    await loaded();
    await user.click(screen.getByRole("tab", { name: "Pools" }));
    expect(screen.getByText("No pools yet.")).toBeInTheDocument();
    await user.type(screen.getByLabelText("New pool name"), "spare");
    await user.click(screen.getByRole("button", { name: "Add pool" }));
    expect(screen.getByRole("heading", { name: "spare" })).toBeInTheDocument();
    expect(screen.getByLabelText("Driver")).toHaveFocus();
    const members = screen.getByRole("list", { name: "Members of spare" });
    const instance = within(members).getByLabelText("Instance");
    expect([...(instance as HTMLSelectElement).options].map((o) => o.text)).toEqual(["Choose an instance", "Codex A", "Type another value..."]);
    await user.selectOptions(instance, "codex-a");
    expect(screen.getByLabelText("Driver")).toHaveValue("codex");
  });

  it("polls member states only while the Pools tab shows", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const settingsPools = vi.fn(async () => ({ pools: [] }));
    renderDialog({ settingsPools });
    await openDialog(user);
    await loaded();
    await act(async () => vi.advanceTimersByTime(20000));
    expect(settingsPools).not.toHaveBeenCalled();
    await user.click(screen.getByRole("tab", { name: "Pools" }));
    await waitFor(() => expect(settingsPools).toHaveBeenCalledTimes(1));
    expect(await screen.findByText(/^States as of \d\d:\d\d, refreshed every 20 seconds\.$/)).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTime(20000));
    expect(settingsPools).toHaveBeenCalledTimes(2);
    await user.click(screen.getByRole("tab", { name: "Board" }));
    await act(async () => vi.advanceTimersByTime(40000));
    expect(settingsPools).toHaveBeenCalledTimes(2);
  });
});
