import { describe, expect, it } from "vitest";
import type { ModelsView } from "../api/board";
import { askModelLine, launchEntries, launchRef, launchShorthand, matchOverrides, parseIssueRef, projectOptions, refIdentity, resolveIssueProject, shorthandProject, unresolvedRefs, type ModelPart } from "./refs";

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
    expect(parseIssueRef("proj-5")).toMatchObject({ tracker: "jira", host: null, scope: "PROJ", key: "PROJ-5", label: "PROJ-5" });
  });

  it("reads Jira keys in any case", () => {
    for (const raw of ["c3-38035", "C3-38035"]) {
      expect(parseIssueRef(raw)).toMatchObject({ tracker: "jira", host: null, scope: "C3", key: "C3-38035" });
    }
    expect(parseIssueRef("jira.example.com/c3-38035")).toMatchObject({ tracker: "jira", host: "jira.example.com", scope: "C3", key: "C3-38035" });
    expect(parseIssueRef("Proj_x-7")).toMatchObject({ key: "PROJ_X-7" });
    expect(parseIssueRef("3c-1")).toBeNull();
    expect(parseIssueRef("c-1")).toBeNull();
    expect(parseIssueRef("c3-0")).toBeNull();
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

describe("refIdentity", () => {
  it("keeps a Jira context path's case and folds the host and key", () => {
    expect(refIdentity("https://jira.example.com/Jira/browse/OPS-9")).not.toBe(refIdentity("https://jira.example.com/jira/browse/OPS-9"));
    expect(refIdentity("https://JIRA.example.com/jira/browse/ops-9")).toBe(refIdentity("https://jira.example.com/jira/browse/OPS-9"));
  });

  it("treats a GitHub issue the same however it is written", () => {
    expect(refIdentity("https://github.com/Acme/Widgets/issues/5")).toBe(refIdentity("acme/widgets#5"));
  });
});

describe("launchRef", () => {
  it("sends Jira keys in their canonical uppercase form", () => {
    expect(launchRef("c3-38035")).toBe("C3-38035");
    expect(launchRef("C3-38035")).toBe("C3-38035");
    expect(launchRef("Jira.Example.com/c3-38035")).toBe("jira.example.com/C3-38035");
  });

  it("leaves URLs and other refs as typed", () => {
    expect(launchRef("https://jira.example.com/browse/c3-38035")).toBe("https://jira.example.com/browse/c3-38035");
    expect(launchRef("acme/widgets#4")).toBe("acme/widgets#4");
    expect(launchRef("widgets issue 4")).toBe("widgets issue 4");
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

  it("applies a site-bound Jira mapping only on its own site", () => {
    const d = models({ trackers: { jira: { PROJ: "docs" }, jiraSites: { PROJ: "jira.acme.example/jira" }, hosts: { "jira.other.example": "gears" } } });
    expect(parseIssueRef("https://jira.acme.example:8443/jira/browse/PROJ-5")?.site).toBe("jira.acme.example:8443/jira");
    expect(parseIssueRef("http://jira.acme.example/jira/browse/PROJ-5")?.site).toBe("http://jira.acme.example/jira");
    expect(parseIssueRef("http://jira.acme.example:8443/jira/browse/PROJ-5")?.site).toBe("http://jira.acme.example:8443/jira");
    expect(parseIssueRef("https://jira.acme.example:80/jira/browse/PROJ-5")?.site).toBe("jira.acme.example:80/jira");
    expect(parseIssueRef("https://jira.acme.example:443/jira/browse/PROJ-5")?.site).toBe("jira.acme.example/jira");
    expect(parseIssueRef("https://jira.acme.example/team/-/issues/12/browse/PROJ-5")).toMatchObject({ tracker: "jira", key: "PROJ-5", site: "jira.acme.example/team/-/issues/12" });
    expect(parseIssueRef("https://jira.acme.example/team/-/issues/12/browse/PROJ-18446744073709551615")).toMatchObject({ tracker: "jira" });
    expect(parseIssueRef("https://jira.acme.example/team/-/issues/12/browse/PROJ-18446744073709551616")).toBeNull();
    expect(parseIssueRef("https://gitlab.acme.example/team/-/issues/12/browse/readme")).toBeNull();
    expect(resolveIssueProject(parseIssueRef("PROJ-5")!, d)?.id).toBe("p-docs");
    expect(resolveIssueProject(parseIssueRef("https://jira.acme.example/jira/browse/PROJ-5")!, d)?.id).toBe("p-docs");
    expect(resolveIssueProject(parseIssueRef("https://jira.acme.example/browse/PROJ-5")!, d)).toBeNull();
    expect(resolveIssueProject(parseIssueRef("https://jira.acme.example:80/jira/browse/PROJ-5")!, d)).toBeNull();
    expect(resolveIssueProject(parseIssueRef("http://jira.acme.example:443/jira/browse/PROJ-5")!, d)).toBeNull();
    expect(resolveIssueProject(parseIssueRef("https://jira.other.example/browse/PROJ-5")!, d)?.id).toBe("p-gears");
    expect(resolveIssueProject(parseIssueRef("jira.other.example/PROJ-5")!, d)?.id).toBe("p-gears");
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

  it("treats duplicate project titles matching a Jira mapping as ambiguous", () => {
    const d = models({
      projects: [
        { id: "p-a", title: "Widgets", remote: { host: "github.com", path: "acme/widgets" } },
        { id: "p-b", title: "widgets", remote: { host: "github.com", path: "other/widgets" } },
      ],
      trackers: { jira: { PROJ: "Widgets" }, hosts: { "jira.acme.example": "Widgets" } },
    });
    expect(resolveIssueProject(parseIssueRef("PROJ-1")!, d)).toBeNull();
    expect(resolveIssueProject(parseIssueRef("https://jira.acme.example/browse/proj-1")!, d)).toBeNull();
    expect(shorthandProject("PROJ#1", d)).toBeNull();
    expect(unresolvedRefs(["PrOj-1", "https://jira.acme.example/browse/proj-1"], new Map(), d).map((x) => x.raw)).toEqual([
      "PrOj-1",
      "https://jira.acme.example/browse/proj-1",
    ]);
  });
});

describe("matchOverrides", () => {
  it("splits typed refs into matched repo overrides and the rest", () => {
    const o = { projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "pool", pool: "fast", source: "user" };
    const d = models({ repoOverrides: [o] });
    expect(matchOverrides(["acme/widgets#4"], new Map(), d, [o])).toEqual({ matched: [o], uses: [1], rest: [], pending: [] });
    expect(matchOverrides(["widgets issue 4", "acme/other#1"], new Map(), d, [o])).toEqual({ matched: [o], uses: [1], rest: ["acme/other#1"], pending: [] });
    expect(matchOverrides(["PROJ-2"], new Map([["PROJ-2", "p-widgets"]]), d, [o])).toEqual({ matched: [o], uses: [1], rest: [], pending: [] });
    expect(matchOverrides(["acme/widgets#4", "acme/widgets#5", "acme/widgets#4"], new Map(), d, [o])).toEqual({ matched: [o], uses: [2], rest: [], pending: [] });
    expect(matchOverrides(["OTHER-9", "nothing issue 3"], new Map(), d, [o])).toEqual({ matched: [], uses: [], rest: [], pending: ["OTHER-9", "nothing issue 3"] });
    expect(matchOverrides([], new Map(), d, [o])).toEqual({ matched: [], uses: [], rest: [], pending: [] });
  });

  it("matches a GitHub ref with no checkout to the first project the launch picks", () => {
    const projects = [
      { id: "p-a", title: "tools a", githubRepo: "acme/tools" },
      { id: "p-b", title: "tools b", githubRepo: "acme/tools" },
    ];
    const b = { projectId: "p-b", title: "tools b", repo: "acme/tools", mode: "pool", pool: "fast", source: "user project override" };
    expect(matchOverrides(["acme/tools#1"], new Map(), models({ projects, repoOverrides: [b] }), [b])).toEqual({ matched: [], uses: [], rest: ["acme/tools#1"], pending: [] });
    const a = { ...b, projectId: "p-a", title: "tools a" };
    expect(matchOverrides(["acme/tools#1"], new Map(), models({ projects, repoOverrides: [b, a] }), [b, a])).toEqual({ matched: [a], uses: [1], rest: [], pending: [] });
    const c = { ...b, projectId: "p-c", title: "tools c" };
    const only = [{ id: "p-c", title: "tools c" }];
    expect(matchOverrides(["acme/tools#1"], new Map(), models({ projects: only, repoOverrides: [c] }), [c])).toEqual({ matched: [], uses: [], rest: ["acme/tools#1"], pending: [] });
  });
});

describe("ask model line", () => {
  it("shows the Ask model, its source, and refresh errors", () => {
    const d = models();
    expect(text(askModelLine({ data: d, error: null }))).toBe("Ask: Claude · sonnet (board setting)");
    expect(text(askModelLine({ data: null, error: "Could not refresh models: down" }))).toBe("Could not refresh models: down");
  });
});

it("prefers a matching remote in T3 order to a GitHub identity, even with two worktrees", () => {
  const identity = { id: "loose", githubRepo: "acme/tools" };
  const remote = { host: "github.com", path: "acme/tools" };
  const d = models({ projects: [identity, { id: "second", remote }, { id: "first", remote }] });
  expect(resolveIssueProject(parseIssueRef("acme/tools#1")!, d)?.id).toBe("second");
  expect(shorthandProject("tools issue 1", d)).toBeNull();
  const loose = models({ projects: [identity] });
  expect(shorthandProject("tools issue 1", loose)?.id).toBe("loose");
  expect(resolveIssueProject(parseIssueRef("http://github.com/acme/tools/issues/1")!, loose)?.id).toBe("loose");
});
