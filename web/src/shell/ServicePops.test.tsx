import { act, cleanup, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, onTestFinished, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { RestartView } from "../api/generated/RestartView";
import type { UpdateProgress } from "../api/generated/UpdateProgress";
import { boardState } from "../test/fixtures";
import type { DictSnapshot, Dictation } from "../voice/dictation";
import { BoardStoreProvider } from "../store/react";
import { VoiceProvider } from "../voice/Voice";
import { PlanContext, type PlanApi } from "../panes/PlanWork";
import { memoryStorage, renderWithStore } from "./harness";
import { callsLine, driftOf, UPDATE_HIDDEN_KEY, UPDATE_RELOADED_KEY, UPDATE_SEEN_KEY, updateProgress, updateRefusal } from "./service";
import { AUTO_RELOAD_RETRY_MS, DriftButton, UPDATE_POLL_MS, UpdateButton } from "./ServicePops";

const service = boardState().service;
const offer = { current: "0.35.0", latest: "0.36.0", available: true, notes: "https://example.test/releases/tag/v0.36.0", command: "inspan update" };

function renderPops(storage = memoryStorage(), api: Partial<BoardApi> = {}, session = memoryStorage()) {
  const reload = vi.fn();
  const out = renderWithStore(
    <>
      <UpdateButton storage={storage} session={session} reload={reload} />
      <DriftButton />
      <p>Elsewhere</p>
      <input aria-label="Draft" />
    </>,
    { api },
  );
  const emit = (patch: Partial<typeof service>) => out.emit({ service: { ...service, ...patch } });
  return { ...out, emit, storage, session, reload };
}

describe("Update button", () => {
  it("offers the update with its command, a copy button and the release notes", async () => {
    const user = userEvent.setup();
    const { emit } = renderPops();
    await emit({ update: offer });
    const btn = screen.getByRole("button", { name: "Update to 0.36.0" });
    expect(btn).toHaveAttribute("aria-expanded", "false");
    await user.click(btn);
    const pop = screen.getByRole("group", { name: "inspan update" });
    expect(pop).toHaveTextContent("Inspan 0.36.0 is outYou run 0.35.0");
    expect(within(pop).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    expect(within(pop).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", offer.notes);
    expect(within(pop).getByRole("button", { name: "Update now" })).toHaveFocus();
    await user.click(within(pop).getByRole("button", { name: "Copy command: inspan update" }));
    expect(await navigator.clipboard.readText()).toBe("inspan update");
    expect(within(pop).getByRole("button", { name: "Copied" })).toBeInTheDocument();
  });

  it("rechecks when opened and follows newer releases through confirmation", async () => {
    const user = userEvent.setup();
    const checkUpdate = vi.fn(async () => { throw new Error("offline"); });
    const { emit } = renderPops(memoryStorage(), { checkUpdate });
    await emit({ update: offer });
    const button = screen.getByRole("button", { name: "Update to 0.36.0" });
    expect(checkUpdate).not.toHaveBeenCalled();
    await user.click(button);
    const pop = screen.getByRole("group", { name: "inspan update" });
    expect(checkUpdate).toHaveBeenCalledTimes(1);
    expect(pop).toHaveTextContent("0.36.0 is out");
    const notes = "https://example.test/releases/tag/v0.37.0";
    await emit({ update: { ...offer, latest: "0.37.0", notes } });
    expect(button).toHaveAccessibleName("Update to 0.37.0");
    expect(pop).toHaveTextContent("Inspan 0.37.0 is outYou run 0.35.0");
    expect(within(pop).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", notes);
    await user.click(within(pop).getByRole("button", { name: "Update now" }));
    await emit({ update: { ...offer, latest: "0.38.0" } });
    expect(pop).toHaveTextContent("Update to 0.38.0?");
    expect(checkUpdate).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape back to its button, and on a click elsewhere", async () => {
    const user = userEvent.setup();
    const { emit } = renderPops();
    await emit({ update: offer });
    const btn = screen.getByRole("button", { name: "Update to 0.36.0" });
    await user.click(btn);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("group", { name: "inspan update" })).toBeNull();
    expect(btn).toHaveFocus();
    await user.click(btn);
    await user.click(screen.getByText("Elsewhere"));
    expect(screen.queryByRole("group", { name: "inspan update" })).toBeNull();
  });

  it("hides until the next release, per version", async () => {
    const user = userEvent.setup();
    const { emit, storage } = renderPops();
    await emit({ update: offer });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Hide until the next release" }));
    expect(screen.queryByRole("button", { name: /Update to/ })).toBeNull();
    expect(storage.data.get(UPDATE_HIDDEN_KEY)).toBe("0.36.0");
    expect(screen.getAllByRole("status").some((s) => s.textContent === "Hidden until a release after 0.36.0.")).toBe(true);
    await emit({ update: { ...offer, latest: "0.37.0" } });
    expect(screen.getByRole("button", { name: "Update to 0.37.0" })).toBeInTheDocument();
  });

  it("stays hidden for a version hidden earlier in this browser", async () => {
    const { emit } = renderPops(memoryStorage({ [UPDATE_HIDDEN_KEY]: "0.36.0" }));
    await emit({ update: offer });
    expect(screen.queryByRole("button", { name: /Update to/ })).toBeNull();
  });

  it("asks for a reload once the service runs a newer version than the page", async () => {
    const { emit } = renderPops();
    await emit({ update: null });
    expect(screen.queryByRole("button", { name: /Reload/ })).toBeNull();
    await emit({ version: "0.36.0", update: null });
    expect(screen.getByRole("button", { name: "Reload for 0.36.0" })).not.toHaveAttribute("aria-expanded");
  });

  it("takes the page version from the served page, even when the first state is already newer", async () => {
    const meta = document.createElement("meta");
    meta.name = "inspan-version";
    meta.content = "0.35.0";
    document.head.append(meta);
    try {
      const { emit } = renderPops();
      await emit({ version: "0.36.0", update: null });
      expect(screen.getByRole("button", { name: "Reload for 0.36.0" })).toBeInTheDocument();
    } finally {
      meta.remove();
    }
  });
});

const progress = (patch: Partial<UpdateProgress> = {}): UpdateProgress => ({
  id: "u1",
  stage: "started",
  from: "0.35.0",
  to: "0.36.0",
  error: null,
  note: null,
  at: "2026-12-10T10:00:00Z",
  automatic: false,
  ...patch,
});

const refused = (status: number, body: Record<string, JsonValue>) => new ApiError("http", String(body.error ?? `HTTP ${status}`), status, body);

const copyOf = (pop: HTMLElement) => [...pop.querySelectorAll("p")].map((p) => p.textContent);

describe("Update now", () => {
  async function confirm(api: Partial<BoardApi>, patch: Partial<typeof service> = {}, user = userEvent.setup()) {
    const out = renderPops(memoryStorage(), api);
    await out.emit({ update: offer, ...patch });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    return { ...out, user, pop: screen.getByRole("group", { name: "inspan update" }) };
  }

  it("asks first, and Cancel starts nothing", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop } = await confirm({ startUpdate });
    expect(within(pop).getByRole("heading", { name: "Update to 0.36.0?" })).toBeInTheDocument();
    expect(copyOf(pop)).toEqual(["Inspan restarts and the board reconnects by itself. Your agent threads keep running."]);
    expect(within(pop).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", offer.notes);
    expect(within(pop).getByRole("button", { name: "Update and restart" })).toHaveFocus();
    await user.click(within(pop).getByRole("button", { name: "Cancel" }));
    expect(startUpdate).not.toHaveBeenCalled();
    expect(within(pop).getByRole("button", { name: "Update now" })).toHaveFocus();
  });

  it.each<[string, RestartView, string]>([
    ["one call on a service that drains", { calls: 1, drainSecs: 40 }, "1 tool call is running. It gets up to 40 seconds to finish."],
    ["several calls on a service that drains", { calls: 2, drainSecs: 25 }, "2 tool calls are running. They get up to 25 seconds to finish."],
    ["one call on a service that is interrupted", { calls: 1, drainSecs: null }, "1 tool call is running. The restart will interrupt it."],
    ["several calls on a service that is interrupted", { calls: 2, drainSecs: null }, "2 tool calls are running. The restart will interrupt them."],
  ])("adds one line for %s", async (_name, restart, line) => {
    const { pop } = await confirm({}, { restart });
    expect(copyOf(pop)).toEqual([expect.stringContaining("Your agent threads keep running."), line]);
    expect(pop).not.toHaveTextContent(/systemd|stop timeout|macOS|Windows|Linux/i);
  });

  it("asks the plain question of a service that does not report its restart, and never polls it", async () => {
    const updateRestart = vi.fn(async () => ({ calls: 2, drainSecs: 40 }));
    const { pop } = await confirm({ updateRestart }, { restart: undefined as unknown as RestartView });
    expect(copyOf(pop)).toHaveLength(1);
    expect(updateRestart).not.toHaveBeenCalled();
  });

  it("keeps the count live while it asks, without a board push, and stops reading once it closes", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    onTestFinished(() => void vi.useRealTimers());
    let restart: RestartView = { calls: 1, drainSecs: 40 };
    const updateRestart = vi.fn(async () => ({ ...restart }));
    const tick = () => act(async () => void (await vi.advanceTimersByTimeAsync(UPDATE_POLL_MS)));
    const { user, pop } = await confirm(
      { updateRestart },
      { restart: { calls: 3, drainSecs: 40 } },
      userEvent.setup({ advanceTimers: vi.advanceTimersByTime.bind(vi) }),
    );
    expect(pop).toHaveTextContent("1 tool call is running. It gets up to 40 seconds to finish.");
    restart = { calls: 2, drainSecs: 40 };
    await tick();
    expect(pop).toHaveTextContent("2 tool calls are running.");
    updateRestart.mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
    await tick();
    expect(pop).toHaveTextContent("2 tool calls are running.");
    restart = { calls: 0, drainSecs: 40 };
    await tick();
    expect(copyOf(pop)).toHaveLength(1);
    await user.click(within(pop).getByRole("button", { name: "Cancel" }));
    updateRestart.mockClear();
    await tick();
    await tick();
    expect(updateRestart).not.toHaveBeenCalled();
  });

  it("starts the update and follows each stage the service reports", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(startUpdate).toHaveBeenCalledTimes(1);
    expect(pop).toHaveTextContent("Starting the update to 0.36.0.");
    expect(screen.getByRole("button", { name: "Updating to 0.36.0" })).toBeInTheDocument();
    expect(within(pop).getByText("Start")).toHaveAttribute("aria-current", "step");
    await emit({ update: { ...offer, progress: progress({ stage: "downloading" }) } });
    expect(pop).toHaveTextContent("Downloading 0.36.0 and checking it.");
    expect(within(pop).getByText("Start")).toHaveAttribute("data-state", "done");
    await emit({ update: { ...offer, progress: progress({ stage: "restarting" }) } });
    expect(pop).toHaveTextContent("Restarting the service on 0.36.0.");
    expect(screen.getAllByRole("status").some((s) => s.textContent === "Restarting the service on 0.36.0.")).toBe(true);
    await emit({ version: "0.36.0", update: { current: "0.36.0", latest: "0.36.0", available: false, progress: progress({ stage: "done" }) } });
    expect(screen.getByRole("button", { name: "Reload for 0.36.0" })).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "inspan update" })).toBeNull();
  });

  it("shows a failed update's error beside the manual command", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: progress({ stage: "failed", error: "checksum mismatch" }) } });
    expect(pop).toHaveTextContent("The update failed: checksum mismatch. Inspan 0.35.0 keeps running.");
    expect(within(pop).getByText(/^The update failed/)).toHaveFocus();
    expect(within(pop).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    expect(within(pop).getByRole("link", { name: "Release notes" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Update to 0.36.0 failed" })).toBeInTheDocument();
    await user.click(within(pop).getByRole("button", { name: "Try again from the board" }));
    expect(within(pop).getByRole("button", { name: "Update and restart" })).toBeInTheDocument();
  });

  it("shows the step that clears a refusal the terminal shares instead of the command", async () => {
    const { user, pop, emit } = await confirm({ startUpdate: vi.fn(async () => ({ progress: progress() })) });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    const nextStep = "Update again when the check finishes.";
    await emit({ update: { ...offer, progress: progress({ stage: "failed", error: "Local is checking its new worker", nextStep }) } });
    const failure = "The update failed: Local is checking its new worker. Inspan 0.35.0 keeps running.";
    expect(copyOf(pop)).toEqual([failure, nextStep]);
    expect(within(pop).getByText(failure)).toHaveFocus();
    expect(screen.getAllByRole("status").some((s) => s.textContent === `${failure} ${nextStep}`)).toBe(true);
    expect(pop).not.toHaveTextContent("inspan update");
    expect(within(pop).queryByRole("button", { name: /Copy command/ })).toBeNull();
    expect(within(pop).getByRole("link", { name: "Release notes" })).toBeInTheDocument();
    await emit({ update: { ...offer, progress: progress({ id: "u2", stage: "failed", error: "checksum mismatch", at: "2026-12-10T10:05:00Z" }) } });
    expect(pop).not.toHaveTextContent(nextStep);
    expect(within(pop).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    await user.click(within(pop).getByRole("button", { name: "Try again from the board" }));
    expect(within(pop).getByRole("button", { name: "Update and restart" })).toBeInTheDocument();
  });

  it("follows the running update on 409 already updating", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(409, { error: "already updating", progress: progress({ id: "u0", stage: "downloading" }) });
    });
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("Downloading 0.36.0 and checking it.");
    await emit({ update: { ...offer, progress: progress({ id: "u0", stage: "restarting" }) } });
    expect(pop).toHaveTextContent("Restarting the service on 0.36.0.");
  });

  it("names a running terminal update on a 409 with no board record", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(409, { error: "already updating", progress: progress({ id: "old", stage: "failed", error: "old failure" }) });
    });
    const { user, pop } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("Another Inspan update is already running, perhaps in a terminal.");
    expect(pop).not.toHaveTextContent("old failure");
    expect(screen.getByRole("button", { name: "Updating to 0.36.0" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "Update to 0.36.0" })).toBeInTheDocument();
  });

  it("sends the user to a terminal on 503", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(503, { error: "this inspan cannot update itself from the board; run `inspan update`", progress: null });
    });
    const { user, pop } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("This Inspan cannot update itself from the board. Run this in a terminal instead:");
    expect(within(pop).getByRole("button", { name: "Copy command: inspan update" })).toBeInTheDocument();
  });

  it("shows a 500's error with the manual command", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(500, { error: "systemd-run failed", progress: null });
    });
    const { user, pop } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("The update did not start: systemd-run failed");
    expect(within(pop).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    expect(within(screen.getByRole("group", { name: "inspan update" })).getByRole("button", { name: "Update now" })).toBeInTheDocument();
  });

  it("ignores an earlier update's finished record", async () => {
    const user = userEvent.setup();
    const { emit } = renderPops();
    await emit({ update: { ...offer, progress: progress({ id: "old", stage: "failed", error: "old failure" }) } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    const pop = screen.getByRole("group", { name: "inspan update" });
    expect(pop).not.toHaveTextContent("old failure");
    expect(within(pop).getByRole("button", { name: "Update now" })).toBeInTheDocument();
  });

  it("asks for a reload when the service restarted since the page loaded (CSRF)", async () => {
    const startUpdate = vi.fn(async () => {
      throw new ApiError("csrf", "missing or wrong X-Inspan-CSRF header", 403, { error: "missing or wrong X-Inspan-CSRF header" });
    });
    const { user, pop } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("The update did not start: the service restarted since this page loaded. Reload the page, then try again.");
    expect(within(pop).getByRole("button", { name: "Reload the page" })).toBeInTheDocument();
  });

  it("shows the access check's own 503 as an error, not as a service that cannot update", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(503, { error: "could not read this host's Tailscale login to check board settings access; try again" });
    });
    const { user, pop } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("The update did not start: could not read this host's Tailscale login");
    expect(pop).not.toHaveTextContent("cannot update itself");
  });

  it("follows the update when the reply was lost but the service started it", async () => {
    const startUpdate = vi.fn(async () => {
      throw new ApiError("network", "The board could not reach inspan.");
    });
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("The board lost the service's reply, so it cannot tell whether the update started.");
    expect(within(pop).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    await emit({ update: { ...offer, progress: progress({ stage: "downloading" }) } });
    expect(pop).toHaveTextContent("Downloading 0.36.0 and checking it.");
  });

  it("shows a fast failure after a lost reply, but not the record from before the click", async () => {
    const startUpdate = vi.fn(async () => {
      throw new ApiError("network", "The board could not reach inspan.");
    });
    const user = userEvent.setup();
    const { emit } = renderPops(memoryStorage(), { startUpdate });
    await emit({ update: { ...offer, progress: progress({ id: "old", stage: "failed", error: "old failure" }) } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    await user.click(screen.getByRole("button", { name: "Update and restart" }));
    const pop = screen.getByRole("group", { name: "inspan update" });
    expect(pop).not.toHaveTextContent("old failure");
    await emit({ update: { ...offer, progress: progress({ id: "u9", stage: "failed", error: "checksum mismatch", at: "2026-12-10T10:05:00Z" }) } });
    expect(pop).toHaveTextContent("The update failed: checksum mismatch.");
  });

  it("offers the next release after an attempt that finished on the old version", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: progress({ stage: "done", note: "already up to date" }) } });
    await emit({ update: { ...offer, latest: "0.37.0", progress: progress({ stage: "done", note: "already up to date" }) } });
    expect(within(screen.getByRole("group", { name: "inspan update" })).getByRole("button", { name: "Update now" })).toBeInTheDocument();
  });

  it("does not show an older failure the browser had when a 409 names another record", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(409, { error: "already updating", progress: progress({ id: "y", stage: "failed", error: "y failure", at: "2026-12-10T10:05:00Z" }) });
    });
    const user = userEvent.setup();
    const { emit } = renderPops(memoryStorage(), { startUpdate });
    await emit({ update: { ...offer, progress: progress({ id: "x", stage: "failed", error: "x failure" }) } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    await user.click(screen.getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: progress({ id: "x", stage: "failed", error: "x failure" }) } });
    const pop = screen.getByRole("group", { name: "inspan update" });
    expect(pop).toHaveTextContent("Another Inspan update is already running");
    expect(pop).not.toHaveTextContent("failure");
  });

  it("keeps a failure of a newer release than the offer", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: progress({ stage: "failed", to: "0.37.0", error: "checksum mismatch" }) } });
    expect(screen.getByRole("group", { name: "inspan update" })).toHaveTextContent("The update failed: checksum mismatch.");
  });

  it("offers the next release after an attempt with no target finished", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress({ to: null }) }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: progress({ stage: "done", to: null }) } });
    await emit({ update: { ...offer, latest: "0.37.0", progress: progress({ stage: "done", to: null }) } });
    expect(within(screen.getByRole("group", { name: "inspan update" })).getByRole("button", { name: "Update now" })).toBeInTheDocument();
  });

  it("shows a failure that arrives after the offer moved on, until the panel is closed", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, latest: "0.37.0", progress: progress({ stage: "downloading", to: "0.37.0" }) } });
    await emit({ update: { ...offer, latest: "0.37.0", progress: progress({ stage: "failed", to: "0.37.0", error: "checksum mismatch" }) } });
    expect(screen.getByRole("group", { name: "inspan update" })).toHaveTextContent("The update failed: checksum mismatch.");
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Update to 0.37.0" }));
    expect(within(screen.getByRole("group", { name: "inspan update" })).getByRole("button", { name: "Update now" })).toBeInTheDocument();
  });

  it("keeps the confirmed attempt over a late record of an older one it never saw", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress({ id: "u2", at: "2026-12-10T10:05:00Z" }) }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: progress({ id: "u0", stage: "failed", error: "u0 failure" }) } });
    expect(pop).toHaveTextContent("Starting the update to 0.36.0.");
    await emit({ update: { ...offer, progress: progress({ id: "u2", stage: "failed", error: "u2 failure", at: "2026-12-10T10:06:00Z" }) } });
    expect(pop).toHaveTextContent("The update failed: u2 failure.");
  });

  it("follows a replacement attempt whatever its timestamp", async () => {
    const { emit } = renderPops();
    await emit({ update: { ...offer, progress: progress({ id: "u1", stage: "restarting", at: "2026-12-10T10:05:00Z" }) } });
    await emit({ update: { ...offer, progress: progress({ id: "u2", stage: "failed", error: "checksum mismatch", at: "2026-12-10T10:00:00Z" }) } });
    expect(screen.getByRole("button", { name: "Update to 0.36.0 failed" })).toBeInTheDocument();
  });

  it("moves to a newer attempt when the one it watched was replaced", async () => {
    const { emit } = renderPops();
    await emit({ update: { ...offer, progress: progress({ id: "u1", stage: "restarting" }) } });
    await emit({ update: { ...offer, progress: progress({ id: "u2", stage: "failed", error: "checksum mismatch", at: "2026-12-10T10:05:00Z" }) } });
    expect(screen.getByRole("button", { name: "Update to 0.36.0 failed" })).toBeInTheDocument();
  });

  it("drops the progress once the reloaded board runs the new version", async () => {
    const { emit } = renderPops();
    await emit({ version: "0.36.0", update: { progress: progress({ stage: "restarting" }) } });
    expect(screen.getByRole("button", { name: "Updating to 0.36.0" })).toBeInTheDocument();
    await emit({ version: "0.36.0", update: { progress: progress({ stage: "done" }) } });
    expect(screen.queryByRole("button", { name: /Update|Reload/ })).toBeNull();
  });

  it("honours a hidden version once another browser's update of it fails", async () => {
    const { emit } = renderPops(memoryStorage({ [UPDATE_HIDDEN_KEY]: "0.36.0" }));
    await emit({ update: { ...offer, progress: progress({ stage: "downloading" }) } });
    expect(screen.getByRole("button", { name: "Updating to 0.36.0" })).toBeInTheDocument();
    await emit({ update: { ...offer, progress: progress({ stage: "failed", error: "checksum mismatch" }) } });
    expect(screen.queryByRole("button", { name: /Update/ })).toBeNull();
    await emit({ update: { ...offer, latest: "0.37.0", progress: progress({ stage: "failed", error: "checksum mismatch" }) } });
    expect(screen.getByRole("button", { name: "Update to 0.37.0" })).toBeInTheDocument();
  });

  it("goes back to the offer from a running terminal update", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(409, { error: "already updating", progress: null });
    });
    const { user, pop } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await user.click(within(pop).getByRole("button", { name: "Back" }));
    expect(within(pop).getByRole("button", { name: "Update now" })).toHaveFocus();
  });

  it("keeps the accepted update over a stale record from an earlier attempt", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress({ id: "u2" }) }));
    const user = userEvent.setup();
    const { emit } = renderPops(memoryStorage(), { startUpdate });
    await emit({ update: { ...offer, progress: progress({ id: "u1", stage: "failed", error: "u1 failure" }) } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    await user.click(screen.getByRole("button", { name: "Update and restart" }));
    const pop = screen.getByRole("group", { name: "inspan update" });
    await emit({ update: { ...offer, progress: progress({ id: "u1", stage: "downloading" }) } });
    expect(pop).toHaveTextContent("Starting the update to 0.36.0.");
    await emit({ update: { ...offer, progress: progress({ id: "u2", stage: "failed", error: "checksum mismatch" }) } });
    expect(pop).toHaveTextContent("The update failed: checksum mismatch.");
  });

  it("keeps a tracked failure when the service has no release check to report", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { progress: progress({ stage: "failed", error: "service did not come back" }) } });
    const now = screen.getByRole("group", { name: "inspan update" });
    expect(now).toHaveTextContent("The update failed: service did not come back. Inspan 0.35.0 keeps running.");
    expect(within(now).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    expect(within(now).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", offer.notes);
    expect(screen.getByRole("button", { name: "Update to 0.36.0 failed" })).toBeInTheDocument();
  });

  it("keeps the failure of an update another browser started", async () => {
    const user = userEvent.setup();
    const checkUpdate = vi.fn(async () => ({}));
    const { emit } = renderPops(memoryStorage(), { checkUpdate });
    await emit({ update: { ...offer, progress: progress({ stage: "downloading" }) } });
    await user.click(screen.getByRole("button", { name: "Updating to 0.36.0" }));
    expect(checkUpdate).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    await emit({ update: { ...offer, progress: progress({ stage: "failed", error: "checksum mismatch" }) } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0 failed" }));
    expect(checkUpdate).toHaveBeenCalledTimes(1);
    const pop = screen.getByRole("group", { name: "inspan update" });
    expect(pop).toHaveTextContent("The update failed: checksum mismatch.");
    const notes = "https://example.test/releases/tag/v0.37.0";
    await emit({ update: { ...offer, latest: "0.37.0", notes, progress: progress({ stage: "failed", error: "checksum mismatch" }) } });
    expect(pop).toHaveTextContent("The update failed: checksum mismatch.");
    expect(within(pop).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", notes);
    await user.click(within(pop).getByRole("button", { name: "Try again from the board" }));
    expect(pop).toHaveTextContent("Update to 0.37.0?");
  });

  it("skips rechecking when reopening a tracked failure with no offer", async () => {
    const user = userEvent.setup();
    const checkUpdate = vi.fn(async () => ({}));
    const { emit } = renderPops(memoryStorage(), { checkUpdate });
    await emit({ update: { progress: progress({ stage: "downloading" }) } });
    await emit({ update: { progress: progress({ stage: "failed", error: "checksum mismatch" }) } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0 failed" }));
    expect(checkUpdate).not.toHaveBeenCalled();
    expect(screen.getByRole("group", { name: "inspan update" })).toHaveTextContent("The update failed: checksum mismatch.");
  });

  it("shows an update another browser started", async () => {
    const { emit } = renderPops();
    await emit({ update: { ...offer, progress: progress({ stage: "downloading" }) } });
    expect(screen.getByRole("button", { name: "Updating to 0.36.0" })).toBeInTheDocument();
  });
});

describe("Automatic updates", () => {
  const auto = (patch: Partial<UpdateProgress> = {}) => progress({ automatic: true, notes: offer.notes, ...patch });
  const waiting = { ...offer, automatic: { state: "waiting" } };
  const group = () => screen.getByRole("group", { name: "inspan update" });

  it("shows a release that waits for running calls, even when it was hidden, with a live count", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    onTestFinished(() => void vi.useRealTimers());
    const user = userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTimeAsync(ms) });
    let calls = 2;
    const updateRestart = vi.fn(async () => ({ calls, drainSecs: 40 }));
    const { emit } = renderPops(memoryStorage({ [UPDATE_HIDDEN_KEY]: "0.36.0" }), { updateRestart });
    await emit({ update: waiting, restart: { calls: 2, drainSecs: 40 } });
    expect(screen.getAllByRole("status").some((s) => s.textContent?.includes("installs by itself once no tool calls are running"))).toBe(true);
    await user.click(screen.getByRole("button", { name: "Waiting to update to 0.36.0" }));
    expect(group()).toHaveTextContent("It installs by itself once no tool calls are running, and the service restarts.");
    expect(group()).toHaveTextContent("2 tool calls are running.");
    expect(within(group()).queryByRole("button", { name: "Hide until the next release" })).toBeNull();
    calls = 1;
    await act(() => vi.advanceTimersByTimeAsync(UPDATE_POLL_MS));
    expect(group()).toHaveTextContent("1 tool call is running.");
    await emit({ update: { ...offer, automatic: null } });
    expect(screen.queryByRole("button", { name: /0\.36\.0/ })).toBeNull();
  });

  it("starts a waiting release at once on Update now", async () => {
    const user = userEvent.setup();
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { emit } = renderPops(memoryStorage(), { startUpdate });
    await emit({ update: waiting });
    await user.click(screen.getByRole("button", { name: "Waiting to update to 0.36.0" }));
    await user.click(within(group()).getByRole("button", { name: "Update now" }));
    await user.click(within(group()).getByRole("button", { name: "Update and restart" }));
    expect(startUpdate).toHaveBeenCalledTimes(1);
    expect(group()).toHaveTextContent("Starting the update to 0.36.0.");
  });

  it("follows a downloaded release that waits for calls, and lets the user stop the wait", async () => {
    const user = userEvent.setup();
    const startUpdate = vi.fn(async () => ({ progress: auto({ stage: "waiting" }) }));
    const updateRestart = vi.fn(async () => ({ calls: 1, drainSecs: 40 }));
    const { emit } = renderPops(memoryStorage(), { startUpdate, updateRestart });
    await emit({ update: { ...offer, progress: auto({ stage: "waiting" }) }, restart: { calls: 1, drainSecs: 40 } });
    await user.click(screen.getByRole("button", { name: "Waiting to update to 0.36.0" }));
    expect(group()).toHaveTextContent("Inspan is updating itself to 0.36.0");
    expect(within(group()).getByText("Wait for tool calls")).toHaveAttribute("aria-current", "step");
    expect(group()).toHaveTextContent("Inspan 0.36.0 is downloaded. It installs once no tool calls are running.");
    expect(group()).toHaveTextContent("1 tool call is running.");
    await user.click(within(group()).getByRole("button", { name: "Update now" }));
    expect(group()).toHaveTextContent("1 tool call is running. It gets up to 40 seconds to finish.");
    await user.click(within(group()).getByRole("button", { name: "Update and restart" }));
    await emit({ update: { ...offer, progress: auto({ stage: "restarting", at: "2026-12-10T10:01:00Z" }) } });
    expect(group()).toHaveTextContent("Restarting the service on 0.36.0.");
  });

  it("returns to the offer when the update was cancelled", async () => {
    const { emit } = renderPops();
    await emit({ update: { ...offer, progress: auto({ stage: "waiting" }) } });
    await emit({ update: { ...offer, progress: auto({ stage: "cancelled", note: "automatic updates were turned off" }) } });
    expect(screen.getByRole("button", { name: "Update to 0.36.0" })).toBeInTheDocument();
  });

  it.each([
    [{ state: "tried" }, "Inspan already tried 0.36.0 once, so it won't install it by itself again."],
    [{ state: "unavailable", reason: "it was built from a checkout" }, "Inspan can't install releases by itself here: it was built from a checkout."],
  ])("keeps the offer and says why it does not install by itself: %o", async (automatic, line) => {
    const user = userEvent.setup();
    const { emit } = renderPops();
    await emit({ update: { ...offer, automatic } });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    expect(group()).toHaveTextContent(line);
    expect(within(group()).getByRole("button", { name: "Update now" })).toBeInTheDocument();
    expect(within(group()).getByRole("button", { name: "Hide until the next release" })).toBeInTheDocument();
  });

  it("says once which version it installed unattended, with its release notes", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage({ [UPDATE_HIDDEN_KEY]: "0.36.0" });
    const update = { current: "0.36.0", latest: "0.36.0", available: false, progress: auto({ stage: "done" }) };
    const first = renderPops(storage);
    await first.emit({ version: "0.36.0", update });
    await user.click(screen.getByRole("button", { name: "Updated to 0.36.0" }));
    expect(within(group()).getByRole("heading", { name: "Inspan updated itself to 0.36.0" })).toBeInTheDocument();
    expect(group()).toHaveTextContent("It ran 0.35.0 before.");
    expect(within(group()).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", offer.notes);
    await user.click(within(group()).getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("button", { name: "Updated to 0.36.0" })).toBeNull();
    expect(storage.data.get(UPDATE_SEEN_KEY)).toBe("u1");
    cleanup();
    const { emit } = renderPops(storage);
    await emit({ version: "0.36.0", update });
    expect(screen.queryByRole("button", { name: "Updated to 0.36.0" })).toBeNull();
  });

  it("says nothing about an update the user started, or one the service no longer runs", async () => {
    const { emit } = renderPops();
    await emit({ version: "0.36.0", update: { progress: progress({ stage: "done" }) } });
    expect(screen.queryByRole("button", { name: /Updated to/ })).toBeNull();
    await emit({ version: "0.36.0", update: { progress: auto({ stage: "done", to: "0.35.9" }) } });
    expect(screen.queryByRole("button", { name: /Updated to/ })).toBeNull();
  });

  it("shows an unattended failure to a page opened later, even for a hidden release, until it is closed", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage({ [UPDATE_HIDDEN_KEY]: "0.36.0" });
    const { emit } = renderPops(storage);
    const update = { ...offer, automatic: { state: "tried" }, progress: auto({ stage: "failed", error: "it did not start. Rolled back to 0.35.0" }) };
    await emit({ update });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0 failed" }));
    expect(group()).toHaveTextContent("The automatic update failed: it did not start. Rolled back to 0.35.0. Inspan 0.35.0 keeps running.");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("button", { name: /0\.36\.0/ })).toBeNull();
    await emit({ update });
    expect(screen.queryByRole("button", { name: /0\.36\.0/ })).toBeNull();
  });

  it("gives an unattended failure up for the next release that installs by itself", async () => {
    const { emit } = renderPops();
    const failure = auto({ stage: "failed", error: "it did not start" });
    await emit({ update: { ...offer, automatic: { state: "tried" }, progress: failure } });
    expect(screen.getByRole("button", { name: "Update to 0.36.0 failed" })).toBeInTheDocument();
    await emit({ update: { ...offer, latest: "0.37.0", automatic: { state: "waiting" }, progress: failure } });
    expect(screen.getByRole("button", { name: "Waiting to update to 0.37.0" })).toBeInTheDocument();
  });

  it("reloads an older page while a later update waits", async () => {
    const { emit, reload } = renderPops();
    await emit({ update: null });
    await emit({ version: "0.36.0", update: { ...offer, latest: "0.37.0", progress: auto({ stage: "waiting", from: "0.36.0", to: "0.37.0" }) } });
    expect(reload).toHaveBeenCalledTimes(1);
  });
});

describe("update progress", () => {
  it("reads only a well-formed record", () => {
    expect(updateProgress({ ...offer, progress: progress() })).toEqual(progress());
    expect(updateProgress({ ...offer, progress: { ...progress(), stage: "exploded" } })).toBeNull();
    expect(updateProgress({ ...offer, progress: { stage: "done" } })).toBeNull();
    expect(updateProgress(null)).toBeNull();
  });

  it("maps each refusal", () => {
    expect(updateRefusal(409, { error: "already updating", progress: null }, "already updating")).toEqual({ kind: "busy", progress: null });
    expect(updateRefusal(503, { error: "x", progress: null }, "x")).toEqual({ kind: "manual" });
    expect(updateRefusal(503, { error: "try again" }, "try again")).toEqual({ kind: "error", message: "try again" });
    expect(updateRefusal(500, { error: "boom", progress: null }, "boom")).toEqual({ kind: "error", message: "boom" });
    expect(updateRefusal(403, { error: "owner only" }, "owner only")).toEqual({ kind: "error", message: "owner only" });
  });
});

describe("Skills drift button", () => {
  const drift = { present: true, release: "0.36.0", installed: "0.35.0", fix: "inspan skills update", fixes: ["inspan skills update"], missingSteps: [] };

  it("names the drift and lists each fix with a copy button", async () => {
    const user = userEvent.setup();
    const { emit } = renderPops();
    await emit({ skills: drift });
    const btn = screen.getByRole("button", { name: "Skills out of date. Fix: inspan skills update" });
    expect(btn).toHaveTextContent("Skills out of date");
    await user.click(btn);
    const pop = screen.getByRole("group", { name: "Inspan workflow skills" });
    expect(pop).toHaveTextContent("The Inspan workflow skills are at 0.35.0; Inspan runs 0.36.0.");
    expect(pop).toHaveTextContent("Run this to fix it:");
    expect(within(pop).getByRole("button", { name: "Copy: inspan skills update" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("group", { name: "Inspan workflow skills" })).toBeNull();
    expect(btn).toHaveFocus();
  });

  it("announces a new drift once, but not the drift the board opened with", async () => {
    const { emit } = renderPops();
    const said = () => screen.getAllByRole("status").map((s) => s.textContent).filter(Boolean);
    await emit({ skills: drift });
    expect(said()).toEqual([]);
    await emit({ skills: { present: false } });
    await emit({ skills: drift });
    expect(said()).toEqual([]);
    await emit({ skills: { ...drift, installed: "0.34.0" } });
    expect(said()).toEqual([
      "Skills out of date. The Inspan workflow skills are at 0.34.0; Inspan runs 0.36.0. Fix: inspan skills update",
    ]);
  });

  it("does not reopen either popover by itself when its status clears and comes back", async () => {
    const user = userEvent.setup();
    const { emit } = renderPops();
    await emit({ update: offer, skills: drift });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: /^Skills out of date/ }));
    expect(screen.getByRole("group", { name: "Inspan workflow skills" })).toBeInTheDocument();
    await emit({ update: null, skills: { present: false } });
    await emit({ update: offer, skills: drift });
    expect(screen.queryByRole("group", { name: "inspan update" })).toBeNull();
    expect(screen.queryByRole("group", { name: "Inspan workflow skills" })).toBeNull();
    expect(screen.getByRole("button", { name: /^Skills out of date/ })).toHaveAttribute("aria-expanded", "false");
  });

  it("shows nothing when no skills are installed", async () => {
    const { emit } = renderPops();
    await emit({ skills: { present: false } });
    expect(screen.queryByRole("button", { name: /Skills|Setup|Service/ })).toBeNull();
  });
});

describe("driftOf", () => {
  const base: Record<string, JsonValue> = { present: true, release: "0.36.0", installed: "0.36.0", fix: null, fixes: [], missingSteps: [] };
  const of = (patch: Record<string, JsonValue>) => driftOf({ ...base, ...patch });

  it("reads each kind of drift", () => {
    expect(of({ serviceStale: true, installed: "0.37.0", fixes: ["systemctl --user restart inspan"] })?.label).toBe("Service needs a restart");
    expect(of({ error: "boom" })).toEqual({ label: "Skills check failed", lines: ["Inspan could not read its workflow skills: boom"], fixes: ["inspan skills status"] });
    expect(of({ foreign: { tool: "npx skills", matchesRelease: false, differingFiles: 3 }, fixes: ["inspan skills adopt"] })?.lines[0]).toBe(
      "The Inspan workflow skills were installed by npx skills, and 3 of their files differ from Inspan 0.36.0. Inspan can take them over and keep them on its release.",
    );
    expect(of({ fix: "inspan skills update --force", fixes: ["inspan skills update --force"] })?.label).toBe("Skills edited");
    expect(of({ installed: null, fix: "inspan skills update", fixes: ["inspan skills update"] })?.label).toBe("Skills not managed");
    const setup = of({ fixes: ["run inspan-setup: new slot models"], missingSteps: [{ kind: "interview", id: "models", slot: "models" }, { kind: "auto", id: "rule:filed-issues" }] });
    expect(setup?.label).toBe("Setup step missing");
    expect(setup?.lines).toEqual(["The filed-issue rule is missing or out of date.", "Setup has a new slot to pick: models."]);
    expect(of({ problem: "bad json", fixes: ["inspan config edit"] })?.label).toBe("Workflow config ignored");
    expect(of({})).toBeNull();
  });
});

describe("Auto-reload after an update", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  const done = { current: "0.36.0", latest: "0.36.0", available: false, progress: progress({ stage: "done" }) };

  it("reloads the board once the update is done and the service runs the new version", async () => {
    const { emit, reload, session } = renderPops();
    await emit({ update: { ...offer, progress: progress({ stage: "restarting" }) } });
    await emit({ version: "0.36.0", update: { ...offer, progress: progress({ stage: "restarting" }) } });
    expect(reload).not.toHaveBeenCalled();
    await emit({ version: "0.36.0", update: done });
    expect(reload).toHaveBeenCalledTimes(1);
    expect(session.data.get(UPDATE_RELOADED_KEY)).toBe("0.36.0");
    await emit({ version: "0.36.0", update: done });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("reloads after an update run in a terminal, with no update record", async () => {
    const { emit, reload } = renderPops();
    await emit({ update: null });
    await emit({ version: "0.36.0", update: null });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("does not reload again when the reloaded page still came from the old version", async () => {
    const meta = document.createElement("meta");
    meta.name = "inspan-version";
    meta.content = "0.35.0";
    document.head.append(meta);
    onTestFinished(() => meta.remove());
    const { emit, reload, session } = renderPops(memoryStorage(), {}, memoryStorage({ [UPDATE_RELOADED_KEY]: "0.36.0" }));
    await emit({ version: "0.36.0", update: done });
    expect(reload).not.toHaveBeenCalled();
    expect(session.data.get(UPDATE_RELOADED_KEY)).toBe("0.36.0");
    const btn = screen.getByRole("button", { name: "Reload for 0.36.0" });
    expect(btn).toHaveAttribute("title", expect.stringContaining("the board reloaded itself once and still got the page from 0.35.0"));
    await userEvent.setup().click(btn);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("reloads for a later version after an earlier guard, and forgets the guard once the page matches", async () => {
    const { emit, reload, session } = renderPops(memoryStorage(), {}, memoryStorage({ [UPDATE_RELOADED_KEY]: "0.34.0" }));
    await emit({ update: null });
    expect(session.data.has(UPDATE_RELOADED_KEY)).toBe(false);
    await emit({ version: "0.36.0", update: done });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("does not reload when it cannot record the reload", async () => {
    const broken = { getItem: () => null, setItem: () => { throw new Error("quota"); }, removeItem: () => {} };
    const reload = vi.fn();
    const out = renderWithStore(<UpdateButton storage={memoryStorage()} session={broken} reload={reload} />);
    await out.emit({ service: { ...service, update: null } });
    await out.emit({ service: { ...service, version: "0.36.0", update: done } });
    expect(reload).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Reload for 0.36.0" })).toBeInTheDocument();
  });

  it("waits while the board is offline", async () => {
    const { emit, reload, sources } = renderPops();
    await emit({ update: null });
    await act(async () => {
      sources.last().emit("state", boardState({ service: { ...service, version: "0.36.0", update: done } }));
      sources.last().fail();
    });
    expect(reload).not.toHaveBeenCalled();
  });

  it("holds while a field has focus, and reloads once it loses it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { emit, reload } = renderPops();
    await emit({ update: null });
    const field = screen.getByRole("textbox", { name: "Draft" });
    field.focus();
    await emit({ version: "0.36.0", update: done });
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS * 2));
    expect(reload).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Reload for 0.36.0" })).toBeInTheDocument();
    field.blur();
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("holds while a field the user edited stays on the page, even emptied, unfocused or hidden", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime.bind(vi) });
    const reload = vi.fn();
    const pops = (track: "shown" | "hidden" | "gone") => (
      <>
        <UpdateButton storage={memoryStorage()} session={memoryStorage()} reload={reload} />
        {track === "gone" ? null : (
          <div hidden={track === "hidden"}>
            <input aria-label="Track" />
          </div>
        )}
      </>
    );
    const out = renderWithStore(pops("shown"));
    await out.emit({ service: { ...service, update: null } });
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Track" });
    await user.type(field, "core");
    await user.clear(field);
    field.blur();
    out.view.rerender(<BoardStoreProvider store={out.store}>{pops("hidden")}</BoardStoreProvider>);
    await out.emit({ service: { ...service, version: "0.36.0", update: done } });
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS * 2));
    expect(reload).not.toHaveBeenCalled();
    out.view.rerender(<BoardStoreProvider store={out.store}>{pops("gone")}</BoardStoreProvider>);
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("does not hold for a search, even focused, which is view state", async () => {
    const user = userEvent.setup();
    const reload = vi.fn();
    const out = renderWithStore(
      <>
        <UpdateButton storage={memoryStorage()} session={memoryStorage()} reload={reload} />
        <input type="search" aria-label="Search the board" data-reload-safe="" />
      </>,
    );
    await out.emit({ service: { ...service, update: null } });
    const search = screen.getByRole("searchbox", { name: "Search the board" });
    await user.type(search, "flaky");
    expect(search).toHaveFocus();
    await out.emit({ service: { ...service, version: "0.36.0", update: done } });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("reloads past a field that only shows a saved value", async () => {
    const { emit, reload } = renderPops();
    await emit({ update: null });
    screen.getByRole<HTMLInputElement>("textbox", { name: "Draft" }).value = "saved-track";
    await emit({ version: "0.36.0", update: done });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("holds while dictation keeps a recording for Retry", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let snap: DictSnapshot = { status: null, clean: true, session: null, notes: { ask: { tone: "bad", text: "Retry in a moment.", retry: { chunks: [], samples: 1, options: {}, words: [], inst: null } } } } as unknown as DictSnapshot;
    const dictation = { subscribe: () => () => {}, getSnapshot: () => snap, active: () => null, cancel: () => {} } as unknown as Dictation;
    const reload = vi.fn();
    const out = renderWithStore(
      <VoiceProvider storage={null} dictation={dictation}>
        <UpdateButton storage={memoryStorage()} session={memoryStorage()} reload={reload} />
      </VoiceProvider>,
    );
    await out.emit({ service: { ...service, update: null } });
    await out.emit({ service: { ...service, version: "0.36.0", update: done } });
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS * 2));
    expect(reload).not.toHaveBeenCalled();
    snap = { ...snap, notes: {} };
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("holds while Plan work keeps picks it has not applied, even closed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const plan: PlanApi = { open: false, drafted: true, show: () => {}, close: () => {} };
    const reload = vi.fn();
    const out = renderWithStore(
      <PlanContext.Provider value={plan}>
        <UpdateButton storage={memoryStorage()} session={memoryStorage()} reload={reload} />
      </PlanContext.Provider>,
    );
    await out.emit({ service: { ...service, update: null } });
    await out.emit({ service: { ...service, version: "0.36.0", update: done } });
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS * 2));
    expect(reload).not.toHaveBeenCalled();
    plan.drafted = false;
    await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("waits for the service's own update record even while this panel asks to confirm", async () => {
    const user = userEvent.setup();
    const { emit, reload } = renderPops();
    await emit({ update: offer });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    await emit({ version: "0.36.0", update: { ...offer, progress: progress({ stage: "restarting" }) } });
    expect(reload).not.toHaveBeenCalled();
    await emit({ version: "0.36.0", update: done });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("reloads after a terminal update that this panel could only report as busy", async () => {
    const user = userEvent.setup();
    const startUpdate = vi.fn(async () => {
      throw refused(409, { error: "already updating", progress: null });
    });
    const { emit, reload } = renderPops(memoryStorage(), { startUpdate });
    await emit({ update: offer });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    await user.click(screen.getByRole("button", { name: "Update and restart" }));
    expect(screen.getByRole("group", { name: "inspan update" })).toHaveTextContent("Another Inspan update is already running");
    await emit({ version: "0.36.0", update: { current: "0.36.0", latest: "0.36.0", available: false } });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("reloads at most once per version until the page matches the service", async () => {
    const meta = document.createElement("meta");
    meta.name = "inspan-version";
    meta.content = "0.35.0";
    document.head.append(meta);
    onTestFinished(() => meta.remove());
    const { emit, reload, session } = renderPops(memoryStorage(), {}, memoryStorage({ [UPDATE_RELOADED_KEY]: "0.36.0" }));
    await emit({ version: "0.37.0", update: null });
    expect(reload).toHaveBeenCalledTimes(1);
    expect(session.data.get(UPDATE_RELOADED_KEY)).toBe("0.36.0 0.37.0");
    await emit({ version: "0.36.0", update: null });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("holds while the page would warn before leaving, or keeps a reply draft", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { emit, reload, store } = renderPops();
    let busy = true;
    const veto = (e: Event) => {
      if (busy) e.preventDefault();
    };
    window.addEventListener("beforeunload", veto);
    try {
      await emit({ update: null });
      await emit({ version: "0.36.0", update: done });
      await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS * 2));
      expect(reload).not.toHaveBeenCalled();
      busy = false;
      store.setDraft("card\u0000k", "half a reply");
      await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS * 2));
      expect(reload).not.toHaveBeenCalled();
      store.setDraft("card\u0000k", "");
      await act(async () => vi.advanceTimersByTime(AUTO_RELOAD_RETRY_MS));
      expect(reload).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener("beforeunload", veto);
    }
  });
});

describe("callsLine", () => {
  it("says nothing with no calls in flight, or when the service does not say how it restarts", () => {
    expect(callsLine(undefined)).toBeNull();
    expect(callsLine({ calls: 0, drainSecs: 40 })).toBeNull();
    expect(callsLine({ calls: 0, drainSecs: null })).toBeNull();
    expect(callsLine({ calls: 2 } as RestartView)).toBeNull();
    expect(callsLine({ drainSecs: 40 } as RestartView)).toBeNull();
  });

  it("names a one-second drain in the singular", () => {
    expect(callsLine({ calls: 2, drainSecs: 1 })).toBe("2 tool calls are running. They get up to 1 second to finish.");
  });
});
