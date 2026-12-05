import { afterEach, describe, expect, it } from "vitest";
import type { JsonObj } from "./conf";
import { applyEdits, confEdits, confStash, editClashes, stashPut, stashTake } from "./stash";

const BASE: JsonObj = { board: { feed: 150, remote: { mode: "tailscale" } }, deny: ["a"], upstreams: { gh: { env: { TOKEN: "ghp_old" } } } };

describe("settings stash", () => {
  afterEach(() => sessionStorage.clear());

  it("records each changed key with its old value and replays it on the file", () => {
    const draft: JsonObj = { board: { feed: 90, remote: { mode: "tailscale" } }, deny: ["a", "b"], flow: { maxTickets: 3 }, upstreams: BASE.upstreams ?? null };
    const edits = confEdits(BASE, draft);
    expect(edits).toEqual([
      { path: ["board", "feed"], value: 90, was: 150 },
      { path: ["deny"], value: ["a", "b"], was: ["a"] },
      { path: ["flow"], value: { maxTickets: 3 } },
    ]);
    expect(applyEdits(BASE, edits)).toEqual(draft);
    expect(applyEdits(BASE, [{ path: ["board", "remote"], was: { mode: "tailscale" } }])).toEqual({ ...BASE, board: { feed: 150 } });
  });

  it("finds the edited keys that changed on disk meanwhile", () => {
    const edits = confEdits(BASE, { ...BASE, board: { feed: 90, remote: { mode: "tailscale" } } });
    expect(editClashes({ ...BASE, deny: [] }, edits)).toEqual([]);
    expect(editClashes({ ...BASE, board: { feed: 120 } }, edits)).toEqual([["board", "feed"]]);
  });

  it("leaves upstreams, secret-named keys and the whole-file JSON text out of storage", () => {
    const draft: JsonObj = {
      board: { feed: 90, remote: { mode: "tailscale" } },
      deny: ["a"],
      upstreams: { gh: { env: { TOKEN: "ghp_new" } } },
      githubApp: { privateKeyPath: "~/key.pem", appId: "Iv1" },
      launch: { note: "use sk-live1234567890abcdef here" },
    };
    const bad = new Map([
      ["", { message: "Not valid JSON", text: '{"upstreams": {"gh": {"env": {"TOKEN": "ghp_new"' }],
      ["roles", { message: "Not valid JSON", text: "[1," }],
      ["board.feed", { message: "Enter a number." }],
    ]);
    const s = confStash({ revision: "r1", tab: "board", base: BASE, draft, bad, renames: new Map(), newPool: "", renaming: null, renameText: "" });
    expect(s?.edits.map((e) => e.path)).toEqual([["board", "feed"]]);
    expect(s?.bad).toEqual([["roles", { message: "Not valid JSON", text: "[1," }]]);
    expect(s?.held).toBe(true);
    expect(JSON.stringify(s)).not.toContain("ghp_new");
    expect(JSON.stringify(s)).not.toContain("sk-live");
  });

  it("keeps or leaves out a pool change whole when any part of it looks like a secret", () => {
    const base: JsonObj = { ...BASE, pools: { fast: { instances: ["a"] } } };
    const draft: JsonObj = { ...BASE, pools: { ghp_abcdefghijklmnop: { instances: ["a"] }, slow: { instances: ["b"] } }, board: { feed: 90, remote: { mode: "tailscale" } } };
    const s = confStash({ revision: "r1", tab: "pools", base, draft, bad: new Map(), renames: new Map([["fast", "ghp_abcdefghijklmnop"]]), newPool: "", renaming: "slow", renameText: "quick" });
    expect(s).toMatchObject({ renames: [], renaming: null, renameText: "", held: true });
    expect(s?.edits.map((e) => e.path)).toEqual([["board", "feed"]]);
    expect(JSON.stringify(s)).not.toContain("ghp_");
  });

  it("is empty when nothing changed and is read once", () => {
    expect(confStash({ revision: "r1", tab: "board", base: BASE, draft: BASE, bad: new Map(), renames: new Map(), newPool: "", renaming: null, renameText: "" })).toBeNull();
    stashPut("workflow", { draft: { review: "sol-loop" } });
    expect(stashTake("workflow")).toEqual({ draft: { review: "sol-loop" } });
    expect(stashTake("workflow")).toBeNull();
  });
});
