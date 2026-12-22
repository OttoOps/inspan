import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { Saved } from "../api/generated/Saved";
import type { SettingsView } from "../api/generated/SettingsView";
import { SettingsProvider } from "../settings/SettingsProvider";
import { boardState } from "../test/fixtures";
import { AutoUpdateOffer } from "./AutoUpdateOffer";
import { renderWithStore } from "./harness";

const TITLE = "Keep Inspan up to date automatically?";
const FILE = { typesafe: { apiKey: "********" }, board: { feed: 33 }, pools: { main: { members: [] } } };

const view = (patch: Partial<SettingsView> = {}): SettingsView => ({
  path: "/etc/inspan/config.json",
  revision: "r1",
  file: FILE,
  values: null,
  defaults: {},
  running: {},
  restart: [],
  errors: [],
  ...patch,
});

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

function renderOffer(api: Partial<BoardApi> = {}, loopback = true) {
  const reload = vi.fn();
  const settings = vi.fn(async () => view());
  const out = renderWithStore(
    <SettingsProvider loopback={loopback}>
      <button type="button" role="tab" className="vtab" aria-selected="true">
        Dispatch
      </button>
      <AutoUpdateOffer reload={reload} />
    </SettingsProvider>,
    { api: { settings, ...api } },
  );
  const offer = (autoUpdateOffer?: { ghProblem: string | null }) => out.emit({ service: { ...boardState().service, autoUpdateOffer } });
  return { ...out, offer, reload, settings };
}

const strip = () => screen.queryByRole("region", { name: TITLE });
const button = (name: string) => screen.getByRole("button", { name });

describe("Automatic updates offer", () => {
  it("shows only while the service offers automatic updates", async () => {
    const { offer } = renderOffer();
    await offer();
    expect(strip()).toBeNull();
    await offer({ ghProblem: null });
    expect(strip()).toHaveTextContent("Inspan waits for active tool calls to finish, then installs new releases and restarts.");
    expect(strip()).not.toHaveTextContent("GitHub CLI");
    await offer();
    expect(strip()).toBeNull();
  });

  it("says what gh needs", async () => {
    const { offer } = renderOffer();
    await offer({ ghProblem: "gh is missing or not signed in; install gh and run gh auth login" });
    expect(strip()).toHaveTextContent("also need the GitHub CLI (gh) on the service's machine. Right now, gh is missing or not signed in; install gh and run gh auth login.");
    expect(button("Enable auto-updates")).toBeInTheDocument();
  });

  it("turns on autoUpdate in the file it just read and keeps every other key", async () => {
    const user = userEvent.setup();
    const saveSettings = vi.fn(async (): Promise<Saved> => ({ revision: "r2", restart: [], warnings: [] }));
    const dismissUpdateOffer = vi.fn(async () => ({}));
    const { offer } = renderOffer({ saveSettings, dismissUpdateOffer });
    await offer({ ghProblem: null });
    await user.click(button("Enable auto-updates"));
    expect(saveSettings.mock.calls).toEqual([[{ revision: "r1", file: { ...FILE, autoUpdate: true } }]]);
    expect(strip()).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent("Automatic updates are on.");
    expect(screen.getByRole("tab", { name: "Dispatch" })).toHaveFocus();
    expect(dismissUpdateOffer).not.toHaveBeenCalled();
    await offer({ ghProblem: null });
    expect(strip()).toBeNull();
  });

  it("saves nothing while the settings file has update checks off", async () => {
    const user = userEvent.setup();
    const saveSettings = vi.fn(async (): Promise<Saved> => ({ revision: "r3", restart: [], warnings: [] }));
    const settings = vi
      .fn<BoardApi["settings"]>()
      .mockResolvedValueOnce(view({ file: { ...FILE, updateCheck: false } }))
      .mockResolvedValue(view({ revision: "r2", file: { ...FILE, updateCheck: true } }));
    const { offer } = renderOffer({ saveSettings, settings });
    await offer({ ghProblem: null });
    await user.click(button("Enable auto-updates"));
    expect(screen.getByRole("alert")).toHaveTextContent(
      "Automatic updates are still off. They need update checks, which are off in the settings file. Turn on Check for updates in Settings, under Runtime, then try again.",
    );
    expect(saveSettings).not.toHaveBeenCalled();
    expect(screen.getByRole("status")).toBeEmptyDOMElement();
    await user.click(button("Enable auto-updates"));
    expect(saveSettings.mock.calls).toEqual([[{ revision: "r2", file: { ...FILE, updateCheck: true, autoUpdate: true } }]]);
    expect(strip()).toBeNull();
  });

  it("keeps the prompt with the error when a save is refused, and reads the settings again on a retry", async () => {
    const user = userEvent.setup();
    const saveSettings = vi
      .fn<BoardApi["saveSettings"]>()
      .mockRejectedValueOnce(new ApiError("http", "config.json changed on disk since it was read, so it was not written; try again", 409))
      .mockRejectedValueOnce(new ApiError("http", "board.feed: must be a number", 422))
      .mockResolvedValueOnce({ revision: "r3", restart: [], warnings: [] });
    const settings = vi.fn<BoardApi["settings"]>().mockResolvedValueOnce(view()).mockResolvedValue(view({ revision: "r2", file: { board: { feed: 50 } } }));
    const { offer } = renderOffer({ saveSettings, settings });
    await offer({ ghProblem: null });
    await user.click(button("Enable auto-updates"));
    expect(within(strip()!).getByRole("alert")).toHaveTextContent("Automatic updates are still off. config.json changed on disk since it was read, so it was not written; try again");
    await user.click(button("Enable auto-updates"));
    expect(within(strip()!).getByRole("alert")).toHaveTextContent("Automatic updates are still off. board.feed: must be a number");
    await user.click(button("Enable auto-updates"));
    expect(strip()).toBeNull();
    expect(saveSettings).toHaveBeenLastCalledWith({ revision: "r2", file: { board: { feed: 50 }, autoUpdate: true } });
  });

  it.each([
    [view({ file: null, errors: [{ field: "", message: "expected a comma at line 3" }] }), "expected a comma at line 3"],
    [view({ file: null }), "Inspan could not read its settings file."],
    [view({ file: { maxTimeoutMs: 2 ** 60 } }), "too large for the browser to keep exactly"],
  ])("saves nothing over a settings file it cannot keep whole", async (read, says) => {
    const user = userEvent.setup();
    const saveSettings = vi.fn<BoardApi["saveSettings"]>();
    const { offer } = renderOffer({ settings: vi.fn(async () => read), saveSettings });
    await offer({ ghProblem: null });
    await user.click(button("Enable auto-updates"));
    expect(within(strip()!).getByRole("alert")).toHaveTextContent(says);
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("says when the saved setting is not running yet, even after the service drops the offer", async () => {
    const user = userEvent.setup();
    const saveSettings = vi.fn(async (): Promise<Saved> => ({ revision: "r2", restart: null, warnings: ["saved, but the service kept the config it was running"] }));
    const { offer } = renderOffer({ saveSettings });
    await offer({ ghProblem: null });
    await user.click(button("Enable auto-updates"));
    await offer();
    expect(screen.getByRole("alert")).toHaveTextContent("Automatic updates are not running yet: saved, but the service kept the config it was running");
    await user.click(button("Close"));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("region")).toBeNull();
  });

  it("dismisses without touching the settings", async () => {
    const user = userEvent.setup();
    const saveSettings = vi.fn<BoardApi["saveSettings"]>();
    const { offer, settings } = renderOffer({ saveSettings });
    await offer({ ghProblem: null });
    await user.click(button("Dismiss"));
    expect(strip()).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent("Dismissed. You can turn on automatic updates later in Settings, under Runtime.");
    expect(screen.getByRole("tab", { name: "Dispatch" })).toHaveFocus();
    expect(settings).not.toHaveBeenCalled();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("keeps the prompt and says so when a dismissal fails", async () => {
    const user = userEvent.setup();
    const dismissUpdateOffer = vi
      .fn<BoardApi["dismissUpdateOffer"]>()
      .mockRejectedValueOnce(new ApiError("http", "disk is full", 500))
      .mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan."))
      .mockResolvedValueOnce({});
    const { offer } = renderOffer({ dismissUpdateOffer });
    await offer({ ghProblem: null });
    await user.click(button("Dismiss"));
    expect(within(strip()!).getByRole("alert")).toHaveTextContent("Not dismissed. disk is full");
    await user.click(button("Dismiss"));
    expect(within(strip()!).getByRole("alert")).toHaveTextContent("The board could not reach inspan. Try again.");
    await user.click(button("Dismiss"));
    expect(strip()).toBeNull();
  });

  it("offers a reload when the page is older than the service", async () => {
    const user = userEvent.setup();
    const dismissUpdateOffer = vi.fn(async () => Promise.reject(new ApiError("csrf", "missing X-Inspan-CSRF", 403)));
    const { offer, reload } = renderOffer({ dismissUpdateOffer });
    await offer({ ghProblem: null });
    await user.click(button("Dismiss"));
    expect(within(strip()!).getByRole("alert")).toHaveTextContent("The service restarted since this page loaded. Reload the page, then try again.");
    await user.click(button("Reload"));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("sends one answer at a time and keeps the prompt until it is stored", async () => {
    const user = userEvent.setup();
    const saved = deferred<Saved>();
    const saveSettings = vi.fn(() => saved.promise);
    const dismissUpdateOffer = vi.fn(async () => ({}));
    const { offer } = renderOffer({ saveSettings, dismissUpdateOffer });
    await offer({ ghProblem: null });
    await user.click(button("Enable auto-updates"));
    await user.click(button("Enabling…"));
    await user.click(button("Dismiss"));
    expect(button("Dismiss")).toHaveAttribute("aria-disabled", "true");
    await offer();
    expect(strip()).toBeInTheDocument();
    await act(async () => saved.resolve({ revision: "r2", restart: [], warnings: [] }));
    expect(strip()).toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(dismissUpdateOffer).not.toHaveBeenCalled();
  });

  it("stays away from a remote browser that may not change settings", async () => {
    const refused = renderOffer({ settings: vi.fn(async () => Promise.reject(new ApiError("http", "only the owner", 403))) }, false);
    await refused.offer({ ghProblem: null });
    await waitFor(() => expect(refused.store.getState().connection).toBe("live"));
    expect(strip()).toBeNull();
    refused.view.unmount();
    const owner = renderOffer({}, false);
    await owner.offer({ ghProblem: null });
    await waitFor(() => expect(strip()).toBeInTheDocument());
  });
});
