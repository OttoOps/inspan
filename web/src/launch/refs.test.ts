import { describe, expect, it } from "vitest";
import type { ModelsView } from "../api/board";
import { askModelLine, launchEntries, launchModelLine, launchShorthand, parseIssueRef, projectOptions, resolveIssueProject, shorthandProject, unresolvedRefs, type ModelPart } from "./refs";

const text = (parts: ModelPart[]) => parts.map((p) => p.s).join("");

const models = (over: Partial<ModelsView> = {}): ModelsView => ({
  instanceLabels: { "claude-1": "Claude" },
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
  ask: { mode: "model", instanceId: "claude-1", model: "sonnet", source: "board" },
  projects: [
    { id: "p-widgets", title: "widgets", remote: { host: "github.com", path: "acme/widgets", port: null } },
    { id: "p-gears", title: "gears", remote: { host: "gitlab.acme.example", path: "acme/gears", port: 443 } },
    { id: "p-docs", title: "docs" },
  ],
  trackers: { jira: { PROJ: "docs" }, hosts: { "gitlab.other.example": "gears" } },
  repoOverrides: [],
  ...over,
});

describe("parseIssueRef", () => {
  it("reads GitHub shorthand and URLs", () => {
    expect(parseIssueRef("acme/widgets#41")).toMatchObject({ tracker: "github", scope: "acme/widgets", key: "41", label: "widgets#41" });
    expect(parseIssueRef("https://github.com/acme/widgets/issues/041")).toMatchObject({ tracker: "github", key: "41", port: 443 });
    expect(parseIssueRef("github.com/acme/widgets/pull/7/")).toMatchObject({ tracker: "github", key: "7" });
    expect(parseIssueRef("acme/widgets#0")).toBeNull();
  });

  it("reads GitLab refs and URLs", () => {
    expect(parseIssueRef("gitlab.acme.example/acme/gears#3")).toMatchObject({ tracker: "gitlab", host: "gitlab.acme.example", scope: "acme/gears", label: "gears#3" });
    expect(parseIssueRef("https://gitlab.acme.example:8443/acme/sub/gears/-/issues/9")).toMatchObject({ tracker: "gitlab", scope: "acme/sub/gears", key: "9", port: 8443 });
  });

  it("reads Jira keys, host keys and browse URLs", () => {
    expect(parseIssueRef("PROJ-123")).toMatchObject({ tracker: "jira", host: null, key: "PROJ-123" });
    expect(parseIssueRef("jira.acme.example/PROJ-5")).toMatchObject({ tracker: "jira", host: "jira.acme.example" });
    expect(parseIssueRef("https://jira.acme.example/browse/proj-5")).toMatchObject({ tracker: "jira", key: "PROJ-5" });
    expect(parseIssueRef("proj-5")).toBeNull();
  });

  it("rejects free text", () => {
    expect(parseIssueRef("widgets issue 41")).toBeNull();
    expect(parseIssueRef("")).toBeNull();
  });
});

describe("launchEntries", () => {
  it("splits lines, and splits a line only when every token is a ref", () => {
    expect(launchEntries("acme/widgets#1, acme/widgets#2\n\n  widgets   issue 41,\nPROJ-1")).toEqual(["acme/widgets#1", "acme/widgets#2", "widgets issue 41", "PROJ-1"]);
  });
});

describe("launchShorthand", () => {
  it("names the project of a shorthand line", () => {
    expect(launchShorthand("widgets issue 41")).toBe("widgets");
    expect(launchShorthand("widgets#41")).toBe("widgets");
    expect(launchShorthand("my widgets: #41")).toBe("my widgets");
    expect(launchShorthand("widgets 41")).toBeNull();
    expect(launchShorthand("https://x#41")).toBeNull();
  });
});

describe("projects", () => {
  it("resolves a shorthand to exactly one project", () => {
    expect(shorthandProject("widgets issue 4", models())?.id).toBe("p-widgets");
    expect(shorthandProject("PROJ#4", models())?.id).toBe("p-docs");
    expect(shorthandProject("nothing issue 4", models())).toBeNull();
  });

  it("resolves an issue ref by remote or tracker map", () => {
    expect(resolveIssueProject(parseIssueRef("gitlab.acme.example/acme/gears#3")!, models())?.id).toBe("p-gears");
    expect(resolveIssueProject(parseIssueRef("PROJ-9")!, models())?.id).toBe("p-docs");
    expect(resolveIssueProject(parseIssueRef("https://gitlab.other.example/x/y/-/issues/1")!, models())?.id).toBe("p-gears");
    expect(resolveIssueProject(parseIssueRef("OTHER-9")!, models())).toBeNull();
  });

  it("lists non-GitHub refs that need a pick, or were picked", () => {
    const refs = ["acme/widgets#1", "OTHER-9", "PROJ-2", "OTHER-9"];
    expect(unresolvedRefs(refs, new Map(), models()).map((x) => x.raw)).toEqual(["OTHER-9"]);
    expect(unresolvedRefs(refs, new Map([["PROJ-2", "p-widgets"]]), models()).map((x) => x.raw)).toEqual(["OTHER-9", "PROJ-2"]);
    expect(unresolvedRefs(refs, new Map(), null).map((x) => x.raw)).toEqual(["OTHER-9", "PROJ-2"]);
  });

  it("labels duplicate project titles by path, then by id", () => {
    const opts = projectOptions([
      { id: "b", title: "Widgets", remote: { path: "acme/widgets" } },
      { id: "a", title: "widgets", remote: { path: "acme/widgets" } },
      { id: "c", title: "Gears" },
    ]);
    expect(opts.map((o) => o.label)).toEqual(["Choose a project...", "Gears", "widgets (a)", "Widgets (b)"]);
  });
});

describe("model lines", () => {
  it("says loading, then the ticket model and its source", () => {
    expect(text(launchModelLine([], new Map(), { data: null, error: null }))).toBe("Model: loading...");
    expect(text(launchModelLine([], new Map(), { data: models(), error: null }))).toBe("Model: Claude · opus · high (default)");
  });

  it("names a repo override that every typed ref uses", () => {
    const d = models({ repoOverrides: [{ projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "pool", pool: "fast", source: "user" }] });
    expect(text(launchModelLine(["acme/widgets#4"], new Map(), { data: d, error: null }))).toBe("widgets: pool fast (user config overrides default)");
    expect(text(launchModelLine(["acme/widgets#4", "acme/other#1"], new Map(), { data: d, error: null }))).toBe(
      "widgets uses user config (pool fast); others use Claude · opus · high (default)",
    );
    expect(text(launchModelLine([], new Map(), { data: d, error: null }))).toBe("Model: Claude · opus · high (default) · widgets overrides via user config");
  });

  it("warns at reserve and shows refresh errors", () => {
    const d = models({ ticket: { mode: "model", instanceId: "claude-1", model: "opus", source: "default", status: "reserve", usageLeft: 3, reserve: 5 } });
    const parts = launchModelLine([], new Map(), { data: d, error: "Could not refresh models: down" });
    expect(parts.find((p) => p.t === "warn")?.s).toBe("At reserve: 3% left, 5% reserve");
    expect(text(parts)).toContain(" · Could not refresh models: down");
    expect(text(askModelLine({ data: d, error: null }))).toBe("Ask: Claude · sonnet (board setting)");
    expect(text(askModelLine({ data: null, error: "Could not refresh models: down" }))).toBe("Could not refresh models: down");
  });
});
