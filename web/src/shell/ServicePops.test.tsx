import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState } from "../test/fixtures";
import { memoryStorage, renderWithStore } from "./harness";
import { driftOf, UPDATE_HIDDEN_KEY } from "./service";
import { DriftButton, UpdateButton } from "./ServicePops";

const service = boardState().service;
const offer = { current: "0.35.0", latest: "0.36.0", available: true, notes: "https://example.test/releases/tag/v0.36.0", command: "inspan update" };

function renderPops(storage = memoryStorage()) {
  const out = renderWithStore(
    <>
      <UpdateButton storage={storage} />
      <DriftButton />
      <p>Elsewhere</p>
    </>,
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
    expect(within(pop).getByRole("button", { name: "Copy command: inspan update" })).toHaveFocus();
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
