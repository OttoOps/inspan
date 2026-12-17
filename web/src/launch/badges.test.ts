import { describe, expect, it } from "vitest";
import { choice, role, target } from "../test/launchOverrides";
import type { RepoOverride } from "../api/board";
import type { ModelsData } from "../settings/models";
import { sourceLabel } from "./refs";
import { badgeSummary, launchBadge, launchBadges, NO_ONCE, onceLine, onceProblem, onceRefusal, onceRoles, onceSummary, onceWire, shortModel, type OncePair } from "./badges";

const models = (over: Partial<ModelsData> = {}): ModelsData => ({
  instanceLabels: { "claude-1": "Claude", "codex-1": "Codex" },
  ticket: { mode: "pool", pool: "claude", model: "claude-opus-5-5", effort: "high", source: "user" },
  worker: { mode: "model", instanceId: "claude-1", model: "claude-opus-5-5", effort: "high", source: "default" },
  pools: [{ name: "claude", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "weighted", members: [{ instanceId: "claude-1" }, { instanceId: "claude-2" }] }],
  projects: [
    { id: "p-widgets", title: "widgets", remote: { host: "github.com", path: "acme/widgets", port: null } },
    { id: "p-gears", title: "gears", remote: { host: "github.com", path: "acme/gears", port: null } },
  ],
  trackers: {},
  repoOverrides: [],
  workerRepoOverrides: [],
  ...over,
});

const ready = (d: ModelsData, error: string | null = null) => ({ data: d, error });
const none = new Map<string, string>();
const widgetsWorker: RepoOverride = { projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "AGENTS.md" };

describe("badge summaries", () => {
  it("names a pool, or a specific model's short name and effort", () => {
    expect(shortModel("claude-opus-5-5")).toBe("opus-5-5");
    expect(shortModel("openai/gpt-5")).toBe("gpt-5");
    const d = models();
    expect(badgeSummary({ mode: "pool", pool: "claude" }, d)).toBe("pool claude");
    expect(badgeSummary({ mode: "model", instanceId: "claude-1", model: "claude-opus-5-5", effort: "high" }, d)).toBe("opus-5-5 · high");
    expect(badgeSummary({ mode: "model", instanceId: "claude-1" }, d)).toBe("Claude");
    expect(badgeSummary({ mode: "default" }, d)).toBe("provider default");
    expect(badgeSummary({ mode: "pool", pool: "claude", error: "no pool" }, d)).toBe("error");
  });
});

describe("launchBadge", () => {
  it("shows both roles with the detail Settings > Launches shows", () => {
    const [ticket, worker] = launchBadges([], none, ready(models()));
    expect(ticket).toEqual({
      role: "ticket",
      name: "Ticket",
      summary: "pool claude",
      tip: ["Ticket launches", "Mode: pool claude", "claudeAgent · claude-opus-5-5 · high · weighted (2 members)", "Source: user config"],
      override: false,
      status: null,
    });
    expect(worker).toEqual({
      role: "worker",
      name: "Worker",
      summary: "opus-5-5 · high",
      tip: ["Worker launches", "Mode: specific model", "Claude · claude-opus-5-5 · high", "Source: default"],
      override: false,
      status: null,
    });
  });

  it("says loading, then marks a failed models fetch as an error", () => {
    expect(launchBadge("worker", [], none, { data: null, error: null })).toMatchObject({ summary: "loading...", status: null });
    expect(launchBadge("worker", [], none, { data: null, error: "Could not refresh models: down" })).toMatchObject({
      summary: "unavailable",
      tip: ["Worker launches", "Could not refresh models: down"],
      status: "error",
    });
    const stale = launchBadge("ticket", [], none, ready(models(), "Could not refresh models: down"));
    expect(stale.summary).toBe("pool claude");
    expect(stale.status).toBe("error");
    expect(stale.tip.at(-1)).toBe("Could not refresh models: down");
  });

  it("marks a slot error without putting it in the badge text", () => {
    const d = models({ worker: { source: "user", error: "workflow config problem: bad pool" } });
    expect(launchBadge("worker", [], none, ready(d))).toEqual({
      role: "worker",
      name: "Worker",
      summary: "error",
      tip: ["Worker launches", "Error: workflow config problem: bad pool", "Source: user config"],
      override: false,
      status: "error",
    });
  });

  it("applies a worker repo override to typed issues in that repo, leaving the ticket badge alone", () => {
    const d = models({ workerRepoOverrides: [widgetsWorker] });
    const [ticket, worker] = launchBadges(["acme/widgets#4"], none, ready(d));
    expect(ticket).toMatchObject({ summary: "pool claude", override: false });
    expect(worker).toEqual({
      role: "worker",
      name: "Worker",
      summary: "gpt-5 · medium",
      tip: ["Worker launches", "Repo override: widgets (acme/widgets) overrides default", "Mode: specific model", "Codex · gpt-5 · medium", "Source: AGENTS.md"],
      override: true,
      status: null,
    });
  });

  it("applies a ticket repo override the same way", () => {
    const o: RepoOverride = { projectId: "p-gears", title: "gears", repo: "acme/gears", mode: "pool", pool: "fast", source: "AGENTS.md" };
    const badge = launchBadge("ticket", ["acme/gears#2"], none, ready(models({ repoOverrides: [o] })));
    expect(badge).toMatchObject({ summary: "pool fast", override: true });
    expect(badge.tip).toContain("Repo override: gears (acme/gears) overrides user config");
  });

  it("finds a worker-only override from repo shorthand", () => {
    const alpha: RepoOverride = { projectId: "p-alpha", title: "Alpha", repo: "acme/widgets2", mode: "pool", pool: "claude", source: "AGENTS.md" };
    const d = models({ projects: [{ id: "p-alpha", title: "Alpha" }], workerRepoOverrides: [alpha] });
    expect(launchBadge("worker", ["widgets2 issue 1"], none, ready(d))).toMatchObject({ summary: "pool claude", override: true });
  });

  it("keeps a GitHub ref off an override for a project on another host", () => {
    const lab: RepoOverride = { projectId: "p-lab", title: "lab", repo: "acme/widgets", mode: "pool", pool: "fast", source: "AGENTS.md" };
    const d = models({ projects: [{ id: "p-lab", title: "lab", remote: { host: "gitlab.example", path: "acme/widgets", port: 443 } }], workerRepoOverrides: [lab] });
    expect(launchBadge("worker", ["acme/widgets#1"], none, ready(d))).toMatchObject({ summary: "opus-5-5 · high", override: false });
    const bare = models({ projects: [{ id: "p-lab", title: "lab", githubRepo: "acme/widgets" }], workerRepoOverrides: [lab] });
    expect(launchBadge("worker", ["acme/widgets#1"], none, ready(bare))).toMatchObject({ summary: "pool fast", override: true });
    const unknown = models({ projects: [{ id: "p-lab", title: "lab" }], workerRepoOverrides: [lab] });
    expect(launchBadge("worker", ["acme/widgets#1"], none, ready(unknown))).toMatchObject({ summary: "opus-5-5 · high", override: false });
  });

  it("lists up to five overrides in the tooltip, unmarked, until a typed issue uses one", () => {
    const badge = launchBadge("worker", [], none, ready(models({ workerRepoOverrides: [widgetsWorker] })));
    expect(badge.override).toBe(false);
    expect(badge.tip.at(-1)).toBe("Repo override for widgets (acme/widgets): AGENTS.md sets Codex · gpt-5 · medium");
    const many = Array.from({ length: 8 }, (_, i) => ({ ...widgetsWorker, projectId: `p${i}`, title: `r${i}`, repo: `acme/r${i}` }));
    const long = launchBadge("worker", [], none, ready(models({ workerRepoOverrides: many })));
    expect(long.tip.filter((l) => l.startsWith("Repo override for"))).toHaveLength(5);
    expect(long.tip.at(-1)).toBe("3 more repo overrides in Settings");
  });

  it("shows mixed when typed issues resolve to different choices, naming each repo and its full choice", () => {
    const badge = launchBadge("worker", ["acme/widgets#4", "acme/gears#1", "acme/other#2"], none, ready(models({ worker: { mode: "pool", pool: "claude", source: "user" }, workerRepoOverrides: [widgetsWorker] })));
    expect(badge).toEqual({
      role: "worker",
      name: "Worker",
      summary: "mixed",
      tip: [
        "Worker launches",
        "Mixed: these issues launch with different models",
        "widgets (acme/widgets): Codex · gpt-5 · medium · AGENTS.md",
        "acme/gears#1, acme/other#2: pool claude · claudeAgent · claude-opus-5-5 · high · weighted (2 members) · user config",
      ],
      override: true,
      status: null,
    });
  });

  it("shows the shared choice, not mixed, when every issue resolves to the same model", () => {
    const same: RepoOverride = { projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "pool", pool: "claude", source: "AGENTS.md" };
    const badge = launchBadge("ticket", ["acme/widgets#4", "acme/gears#1"], none, ready(models({ repoOverrides: [same] })));
    expect(badge).toEqual({
      role: "ticket",
      name: "Ticket",
      summary: "pool claude",
      tip: ["Ticket launches", "Mode: pool claude", "claudeAgent · claude-opus-5-5 · high · weighted (2 members)", "widgets (acme/widgets): AGENTS.md", "acme/gears#1: user config"],
      override: true,
      status: null,
    });
  });

  it("marks an override that has an error", () => {
    const bad = { ...widgetsWorker, error: "unknown model" };
    const one = launchBadge("worker", ["acme/widgets#4"], none, ready(models({ workerRepoOverrides: [bad] })));
    expect(one).toMatchObject({ summary: "error", override: true, status: "error" });
    expect(one.tip).toContain("Error: unknown model");
    const mixed = launchBadge("worker", ["acme/widgets#4", "acme/gears#1"], none, ready(models({ workerRepoOverrides: [bad] })));
    expect(mixed).toMatchObject({ summary: "mixed", override: true, status: "error" });
    expect(mixed.tip).toContain("widgets (acme/widgets): error - unknown model · AGENTS.md");
  });

  it("keeps the override mark when the override is at its reserve", () => {
    const d = models({ worker: { mode: "model", instanceId: "claude-1", model: "claude-opus-5-5", source: "user", status: "reserve", usageLeft: 3, reserve: 5 } });
    const base = launchBadge("worker", [], none, ready(d));
    expect(base).toMatchObject({ override: false, status: "reserve" });
    expect(base.tip).toContain("At reserve: 3% left, 5% reserve");
    const low = { ...widgetsWorker, status: "reserve", usageLeft: 2, reserve: 10 };
    expect(launchBadge("worker", ["acme/widgets#4"], none, ready(models({ workerRepoOverrides: [low] })))).toMatchObject({ override: true, status: "reserve" });
  });

  it("flags typed issues when the T3 projects behind repo overrides could not load", () => {
    const d = models({ projects: [], projectsError: "T3 is down" });
    expect(launchBadge("worker", [], none, ready(d)).status).toBeNull();
    const badge = launchBadge("worker", ["acme/widgets#4"], none, ready(d));
    expect(badge.status).toBe("error");
    expect(badge.tip.at(-1)).toBe("Repo overrides unknown: could not load T3 projects: T3 is down");
  });

  it("names refs that still need a project instead of giving them the base model", () => {
    const d = models({ trackers: {}, workerRepoOverrides: [widgetsWorker] });
    const badge = launchBadge("worker", ["acme/widgets#4", "PROJ-7"], none, ready(d));
    expect(badge).toMatchObject({ summary: "gpt-5 · medium", override: true });
    expect(badge.tip.at(-1)).toBe("PROJ-7: needs a project before its model is known");
  });

  it("shows error, not mixed, when every typed repo's override fails", () => {
    const a = { ...widgetsWorker, mode: "pool", pool: "gone", instanceId: null, model: null, effort: null, error: "unknown pool gone" };
    const b = { ...a, projectId: "p-gears", title: "gears", repo: "acme/gears" };
    const badge = launchBadge("worker", ["acme/widgets#4", "acme/gears#1"], none, ready(models({ workerRepoOverrides: [a, b] })));
    expect(badge).toEqual({
      role: "worker",
      name: "Worker",
      summary: "error",
      tip: ["Worker launches", "widgets (acme/widgets): error - unknown pool gone · AGENTS.md", "gears (acme/gears): error - unknown pool gone · AGENTS.md"],
      override: true,
      status: "error",
    });
  });

  it("caps the repos a mixed tooltip lists", () => {
    const projects = Array.from({ length: 9 }, (_, i) => ({ id: `p${i}`, title: `r${i}`, remote: { host: "github.com", path: `acme/r${i}`, port: null } }));
    const ovrs = projects.map((p, i) => ({ ...widgetsWorker, projectId: p.id, title: p.title, repo: p.remote.path, effort: `e${i}` }));
    const badge = launchBadge("worker", projects.map((p) => `${p.remote.path}#1`), none, ready(models({ projects, workerRepoOverrides: ovrs })));
    expect(badge.summary).toBe("mixed");
    expect(badge.tip.filter((l) => l.startsWith("r"))).toHaveLength(6);
    expect(badge.tip.at(-1)).toBe("3 more issues");
  });

  it("matches shorthand against each role's own overrides", () => {
    const ticketO: RepoOverride = { projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "pool", pool: "fast", source: "AGENTS.md" };
    const stale: RepoOverride = { projectId: "p-old", title: "old", repo: "acme/widgets", mode: "pool", pool: "slow", source: "AGENTS.md" };
    const d = models({ projects: [{ id: "p-widgets", title: "widgets", remote: { host: "github.com", path: "acme/widgets", port: null } }, { id: "p-old", title: "old" }], repoOverrides: [ticketO], workerRepoOverrides: [stale] });
    expect(launchBadge("ticket", ["widgets issue 1"], none, ready(d))).toMatchObject({ summary: "pool fast", override: true });
  });

  it("keeps an error row when capping a mixed tooltip, and counts the hidden issues", () => {
    const projects = Array.from({ length: 6 }, (_, i) => ({ id: `p${i}`, title: `r${i}`, remote: { host: "github.com", path: `acme/r${i}`, port: null } }));
    const ovrs = projects.map((p, i) => ({ ...widgetsWorker, projectId: p.id, title: p.title, repo: p.remote.path, effort: `e${i}` }));
    const d = models({ projects, workerRepoOverrides: ovrs, worker: { source: "user", error: "unknown pool gone" } });
    const badge = launchBadge("worker", [...projects.map((p) => `${p.remote.path}#1`), "acme/x#1", "acme/y#1"], none, ready(d));
    expect(badge.status).toBe("error");
    expect(badge.tip[2]).toBe("acme/x#1, acme/y#1: error - unknown pool gone · user config");
    expect(badge.tip.at(-1)).toBe("1 more issue");
  });

  it("says a launch needs a project when every typed ref is unresolved", () => {
    const badge = launchBadge("worker", ["PROJ-7"], none, ready(models()));
    expect(badge).toEqual({
      role: "worker",
      name: "Worker",
      summary: "needs project",
      tip: ["Worker launches", "Without a repo override: Claude · claude-opus-5-5 · high · default", "PROJ-7: needs a project before its model is known"],
      override: false,
      status: null,
      unknown: "PROJ-7: needs a project before its model is known",
    });
  });

  it("counts every hidden issue past the mixed cap, and shows the fallback's reserve when every ref needs a project", () => {
    const projects = Array.from({ length: 7 }, (_, i) => ({ id: `p${i}`, title: `r${i}`, remote: { host: "github.com", path: `acme/r${i}`, port: null } }));
    const ovrs = projects.map((p, i) => ({ ...widgetsWorker, projectId: p.id, title: p.title, repo: p.remote.path, effort: `e${i}` }));
    const refs = [...projects.map((p) => `${p.remote.path}#1`), "acme/r6#2"];
    expect(launchBadge("worker", refs, none, ready(models({ projects, workerRepoOverrides: ovrs }))).tip.at(-1)).toBe("2 more issues");
    const low = models({ worker: { mode: "model", instanceId: "claude-1", model: "claude-opus-5-5", source: "user", status: "reserve", usageLeft: 3, reserve: 5 } });
    expect(launchBadge("worker", ["PROJ-7"], none, ready(low))).toMatchObject({ summary: "needs project", status: "reserve" });
    expect(launchBadge("worker", ["PROJ-7"], none, ready(low)).tip).toContain("At reserve: 3% left, 5% reserve");
  });
});


it("uses each project's effective role, including a shared origin, a clear, and a model error", () => {
  const remote = { host: "github.com", path: "acme/widgets" };
  const repo = choice({ mode: "pool", pool: "fast", source: "user repo override" });
  const own = choice({ mode: "model", model: "gpt", source: "user project override" });
  const second = target("project", "second", { label: "widgets · second", ticket: role(repo, own), worker: role(choice(), own) });
  const loose = target("project", "loose", { worker: role(choice(), choice({ ...own, error: "gpt unavailable" })) });
  const d = models({
    projects: [{ id: "first", remote }, { id: "second", remote }, { id: "loose", githubRepo: "acme/tools" }],
    launchOverrides: { targets: [second, target("project", "first", { ticket: role(repo) }), loose], problems: [] },
  });
  const badges = (...refs: string[]) => launchBadges(refs, none, ready(d));
  expect(badges("acme/widgets#3").map((b) => b.summary)).toEqual(["pool fast", "opus-5-5 · high"]);
  expect(badges("second issue 4")[0]?.tip).toContain("Project override: widgets · second overrides user config");
  expect(badges("second issue 4", "acme/widgets#3")[0]?.summary).toBe("mixed");
  expect(badges("acme/tools#1")[1]).toMatchObject({ summary: "error", status: "error" });
  expect(badges("http://github.com/acme/tools/issues/1")).toEqual(badges("https://github.com/acme/tools/issues/1"));
  second.ticket = role(repo);
  expect(badges("second issue 4").map((b) => b.summary)).toEqual(["pool fast", "gpt"]);
  expect(launchBadge("worker", ["OPS-3"], new Map([["OPS-3", "second"]]), ready(d)).summary).toBe("gpt");
});

describe("this launch only", () => {
  const withProviders = (over: Partial<ModelsData> = {}) =>
    models({
      providers: [
        { id: "claude-1", models: [{ id: "claude-opus-5-5", efforts: ["high", "low"] }] },
        { id: "codex-1", models: [{ id: "gpt-5", efforts: ["medium"] }] },
      ],
      ...over,
    });
  const codex: OncePair = { ...NO_ONCE, worker: { mode: "model", provider: "codex-1", model: "gpt-5", effort: "medium" } };
  const both: OncePair = { ticket: { mode: "pool", pool: "claude" }, worker: codex.worker };

  it("sends only the roles that do not inherit, and nothing when both inherit", () => {
    expect(onceWire(NO_ONCE)).toBeNull();
    expect(onceRoles(NO_ONCE)).toEqual([]);
    expect(onceWire(codex)).toEqual({ worker: { mode: "model", provider: "codex-1", model: "gpt-5", effort: "medium" } });
    expect(onceRoles(both)).toEqual(["ticket", "worker"]);
    expect(onceWire(both)).toEqual({ ticket: { mode: "pool", pool: "claude" }, worker: codex.worker });
  });

  it("summarises a choice the way the badges do", () => {
    const d = withProviders();
    expect(onceSummary(codex.worker)).toBe("gpt-5 · medium");
    expect(onceSummary({ mode: "model", provider: "claude-1", model: "claude-opus-5-5" })).toBe("opus-5-5");
    expect(onceSummary(both.ticket)).toBe("pool claude");
    expect(onceLine(codex.worker, d)).toBe("Codex · gpt-5 · medium");
    expect(onceLine({ mode: "model", provider: "claude-1", model: "claude-opus-5-5" }, d)).toBe("Claude · claude-opus-5-5 · default effort");
    expect(sourceLabel("launch")).toBe("this launch only");
  });

  it("names an explicit choice T3 or the config no longer offers, and never guesses without the lists", () => {
    const d = withProviders();
    expect(onceProblem(codex.worker, d)).toBeNull();
    expect(onceProblem({ mode: "inherit" }, d)).toBeNull();
    expect(onceProblem({ mode: "pool", pool: "gone" }, d)).toBe("pool gone is not configured");
    expect(onceProblem({ mode: "model", provider: "lost-1", model: "gpt-5" }, d)).toBe("instance lost-1 is not available");
    expect(onceProblem({ mode: "model", provider: "codex-1", model: "gpt-9" }, d)).toBe("Codex does not offer gpt-9");
    expect(onceProblem({ mode: "model", provider: "codex-1", model: "gpt-5", effort: "max" }, d)).toBe("gpt-5 on Codex does not offer effort max");
    expect(onceProblem({ mode: "model", provider: "lost-1", model: "gpt-5" }, withProviders({ capabilitiesError: "T3 down" }))).toBeNull();
    expect(onceProblem({ mode: "model", provider: "lost-1", model: "gpt-5" }, models())).toBeNull();
    expect(onceProblem(codex.worker, null)).toBeNull();
  });

  it("names why an instance cannot launch, ahead of its model and effort", () => {
    const d = withProviders({
      providers: [
        { id: "claude-1", launchProblem: null, models: [{ id: "claude-opus-5-5", efforts: ["high"] }] },
        { id: "codex-1", launchProblem: "Provider is not authenticated.", models: [{ id: "gpt-5", efforts: ["medium"] }] },
      ],
    });
    const why = "instance Codex cannot launch now: Provider is not authenticated";
    expect(onceProblem(codex.worker, d)).toBe(why);
    expect(onceProblem({ mode: "model", provider: "codex-1", model: "gpt-9", effort: "max" }, d)).toBe(why);
    expect(onceProblem({ mode: "model", provider: "claude-1", model: "claude-opus-5-5" }, d)).toBeNull();
    expect(onceRefusal(codex, d)).toEqual({ role: "worker", why });
    expect(onceRefusal(codex, withProviders())).toBeNull();
    expect(onceRefusal({}, d)).toBeNull();
    const down = withProviders({ providers: [], capabilitiesError: "T3 down" });
    expect(onceProblem(codex.worker, { ...down, knownProviders: d.providers })).toBe(why);
    expect(onceProblem(codex.worker, { ...down, knownProviders: withProviders().providers })).toBeNull();
    expect(onceProblem(codex.worker, down)).toBeNull();
    expect(onceProblem({ mode: "pool", pool: "gone" }, { ...down, knownProviders: d.providers })).toBe("pool gone is not configured");
    const [, worker] = launchBadges([], none, ready(d), codex);
    expect(worker).toMatchObject({ summary: "unavailable", status: "error", temp: true });
    expect(worker!.tip).toContain(`Unavailable: ${why}`);
  });

  it("marks only the temporary role, with what it replaces and that settings stay", () => {
    const [ticket, worker] = launchBadges(["acme/widgets#4"], none, ready(withProviders()), codex);
    expect(ticket).toEqual(launchBadge("ticket", ["acme/widgets#4"], none, ready(withProviders())));
    expect(ticket!.temp).toBeUndefined();
    expect(worker).toEqual({
      role: "worker",
      name: "Worker",
      summary: "gpt-5 · medium",
      tip: ["Worker launches", "This launch only", "Mode: specific model", "Codex · gpt-5 · medium", "Instead of: opus-5-5 · high", "Saved settings stay as they are"],
      override: false,
      status: null,
      temp: true,
    });
  });

  it("states a batch's scope and keeps the inherited role's mixed summary", () => {
    const d = withProviders({ workerRepoOverrides: [widgetsWorker] });
    const refs = ["acme/widgets#4", "acme/other#2"];
    const [ticket, worker] = launchBadges(refs, none, ready(d), { ...NO_ONCE, ticket: { mode: "pool", pool: "claude" } });
    expect(ticket).toMatchObject({ summary: "pool claude", temp: true, override: false });
    expect(ticket!.tip.slice(0, 4)).toEqual(["Ticket launches", "This launch only, for all 2 issues", "Mode: pool claude", "claudeAgent · claude-opus-5-5 · high · weighted (2 members)"]);
    expect(worker).toEqual(launchBadge("worker", refs, none, ready(d)));
    expect(worker).toMatchObject({ summary: "mixed", override: true });
    const [, overridden] = launchBadges(refs, none, ready(d), codex);
    expect(overridden!.tip).toContain("Instead of: mixed");
    expect(overridden).toMatchObject({ summary: "gpt-5 · medium", override: false, temp: true });
  });

  it("marks an unavailable explicit choice as an error without a substitute", () => {
    const d = withProviders({ providers: [{ id: "claude-1", models: [{ id: "claude-opus-5-5", efforts: ["high"] }] }] });
    const [, worker] = launchBadges([], none, ready(d), codex);
    expect(worker).toMatchObject({ summary: "unavailable", status: "error", temp: true });
    expect(worker!.tip).toContain("Unavailable: instance Codex is not available");
    const [, stale] = launchBadges([], none, ready(withProviders(), "Could not refresh models: down"), codex);
    expect(stale).toMatchObject({ summary: "gpt-5 · medium", status: "error" });
    expect(stale!.tip.at(-1)).toBe("Could not refresh models: down");
  });
});
