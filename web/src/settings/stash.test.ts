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

  it("leaves upstreams and the whole-file JSON text out of storage", () => {
    const draft: JsonObj = { board: { feed: 90, remote: { mode: "tailscale" } }, deny: ["a"], upstreams: { gh: { env: { TOKEN: "ghp_new" } } } };
    const bad = new Map([
      ["", { message: "Not valid JSON", text: '{"upstreams": {"gh": {"env": {"TOKEN": "ghp_new"' }],
      ["roles", { message: "Not valid JSON", text: "[1," }],
      ["board.feed", { message: "Enter a number." }],
    ]);
    const s = confStash({ revision: "r1", tab: "board", base: BASE, draft, bad, renames: new Map(), newPool: "", renaming: null, renameText: "", stale: ["upstreams", "board.feed"] });
    expect(s?.edits.map((e) => e.path)).toEqual([["board", "feed"]]);
    expect(s?.bad).toEqual([["roles", { message: "Not valid JSON", text: "[1," }]]);
    expect(s?.stale).toEqual(["board.feed"]);
    expect(s).toMatchObject({ held: true, secret: false });
    expect(JSON.stringify(s)).not.toContain("ghp_new");
    expect(JSON.stringify(s)).not.toContain("upstreams");
  });

  it("keeps nothing of a draft when any part of it looks like a secret", () => {
    const safe: JsonObj = { ...BASE, board: { feed: 90, remote: { mode: "tailscale" } } };
    const drafts: JsonObj[] = [
      { ...safe, githubApp: { privateKeyPath: "~/key.pem" } },
      { ...safe, launch: { note: "use sk-live1234567890abcdef here" } },
      { ...safe, pools: { ghp_abcdefghijklmnop: { instances: ["a"] } } },
    ];
    for (const draft of drafts) {
      const s = confStash({ revision: "r1", tab: "board", base: BASE, draft, bad: new Map(), renames: new Map(), newPool: "", renaming: null, renameText: "", stale: ["board.feed"] });
      expect(s).toMatchObject({ edits: [], bad: [], renames: [], newPool: "", renaming: null, stale: ["board.feed"], held: true, secret: true });
    }
    const renamed = confStash({ revision: "r1", tab: "pools", base: BASE, draft: safe, bad: new Map(), renames: new Map([["fast", "ghp_abcdefghijklmnop"]]), newPool: "", renaming: null, renameText: "" });
    expect(renamed).toMatchObject({ edits: [], renames: [], secret: true });
    expect(JSON.stringify(renamed)).not.toContain("ghp_");
  });

  it("keeps a pool name that only contains a word like session", () => {
    const draft: JsonObj = { ...BASE, board: { feed: 90, remote: { mode: "tailscale" } }, pools: { "session-review": { instances: ["a"] } } };
    const s = confStash({ revision: "r1", tab: "pools", base: BASE, draft, bad: new Map(), renames: new Map([["auth-pool", "session-pool"]]), newPool: "token-pool", renaming: null, renameText: "" });
    expect(s).toMatchObject({ secret: false, newPool: "token-pool", renames: [["auth-pool", "session-pool"]] });
    expect(s?.edits.map((e) => e.path)).toEqual([["board", "feed"], ["pools"]]);
  });

  it("is empty when nothing changed and is read once", () => {
    expect(confStash({ revision: "r1", tab: "board", base: BASE, draft: BASE, bad: new Map(), renames: new Map(), newPool: "", renaming: null, renameText: "" })).toBeNull();
    stashPut("workflow", { draft: { review: "sol-loop" } });
    expect(stashTake("workflow")).toEqual({ draft: { review: "sol-loop" } });
    expect(stashTake("workflow")).toBeNull();
  });
});
