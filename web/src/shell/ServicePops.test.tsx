import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { UpdateProgress } from "../api/generated/UpdateProgress";
import { boardState } from "../test/fixtures";
import { memoryStorage, renderWithStore } from "./harness";
import { driftOf, UPDATE_HIDDEN_KEY, updateProgress, updateRefusal } from "./service";
import { DriftButton, UpdateButton } from "./ServicePops";

const service = boardState().service;
const offer = { current: "0.35.0", latest: "0.36.0", available: true, notes: "https://example.test/releases/tag/v0.36.0", command: "inspan update" };

function renderPops(storage = memoryStorage(), api: Partial<BoardApi> = {}) {
  const out = renderWithStore(
    <>
      <UpdateButton storage={storage} />
      <DriftButton />
      <p>Elsewhere</p>
    </>,
    { api },
  );
  const emit = (patch: Partial<typeof service>) => out.emit({ service: { ...service, ...patch } });
  return { ...out, emit, storage };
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
    expect(pop).toHaveTextContent("Inspan 0.36.0 is out; you run 0.35.0.");
    expect(within(pop).getByText("inspan update", { selector: "code" })).toBeInTheDocument();
    expect(within(pop).getByRole("link", { name: "Release notes" })).toHaveAttribute("href", offer.notes);
    expect(within(pop).getByRole("button", { name: "Update now" })).toHaveFocus();
    await user.click(within(pop).getByRole("button", { name: "Copy command: inspan update" }));
    expect(await navigator.clipboard.readText()).toBe("inspan update");
    expect(within(pop).getByRole("button", { name: "Copied" })).toBeInTheDocument();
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
  ...patch,
});

const refused = (status: number, body: Record<string, JsonValue>) => new ApiError("http", String(body.error ?? `HTTP ${status}`), status, body);

describe("Update now", () => {
  async function confirm(api: Partial<BoardApi>) {
    const user = userEvent.setup();
    const out = renderPops(memoryStorage(), api);
    await out.emit({ update: offer });
    await user.click(screen.getByRole("button", { name: "Update to 0.36.0" }));
    await user.click(screen.getByRole("button", { name: "Update now" }));
    return { ...out, user, pop: screen.getByRole("group", { name: "inspan update" }) };
  }

  it("asks first, and Cancel starts nothing", async () => {
    const startUpdate = vi.fn(async () => ({ progress: progress() }));
    const { user, pop } = await confirm({ startUpdate });
    expect(pop).toHaveTextContent("Update to 0.36.0 now? Inspan restarts to install it.");
    expect(pop).toHaveTextContent("runs in flight finish before the restart");
    expect(within(pop).getByRole("button", { name: "Update and restart" })).toHaveFocus();
    await user.click(within(pop).getByRole("button", { name: "Cancel" }));
    expect(startUpdate).not.toHaveBeenCalled();
    expect(within(pop).getByRole("button", { name: "Update now" })).toHaveFocus();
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
    expect(pop).toHaveTextContent("Downloading 0.36.0 and checking its checksum and provenance.");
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

  it("follows the running update on 409 already updating", async () => {
    const startUpdate = vi.fn(async () => {
      throw refused(409, { error: "already updating", progress: progress({ id: "u0", stage: "downloading" }) });
    });
    const { user, pop, emit } = await confirm({ startUpdate });
    await user.click(within(pop).getByRole("button", { name: "Update and restart" }));
    expect(pop).toHaveTextContent("Downloading 0.36.0 and checking its checksum and provenance.");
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

  it("shows an update another browser started", async () => {
    const { emit } = renderPops();
    await emit({ update: { ...offer, progress: progress({ stage: "downloading" }) } });
    expect(screen.getByRole("button", { name: "Updating to 0.36.0" })).toBeInTheDocument();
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
