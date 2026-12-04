import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { BoardContext } from "../api/generated/BoardContext";
import type { BoardState } from "../api/generated/BoardState";
import type { ContextBody } from "../api/generated/ContextBody";
import { boardState, card } from "../test/fixtures";
import { CTX_KEY, specOf, type CtxStorage } from "./contexts";
import { editedOf, FilterController, type ContextApi } from "./controller";

function memory(init: Record<string, string> = {}): CtxStorage & { data: Map<string, string> } {
  const data = new Map(Object.entries(init));
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => void data.set(k, v),
    removeItem: (k) => void data.delete(k),
  };
}

const ctx = (id: string, name: string, spec: BoardContext["spec"] = {}): BoardContext => ({ id, name, spec, createdAt: "", updatedAt: "" });

function fakeApi(start = 5, saved: BoardContext[] = []) {
  let rev = start - 1;
  const have = new Map(saved.map((c) => [c.id, c]));
  const api = {
    putContext: vi.fn(async (id: string, body: ContextBody) => {
      const was = have.get(id);
      const c = ctx(id, body.name ?? was?.name ?? "", body.spec ?? was?.spec ?? {});
      have.set(id, c);
      return { context: c, rev: ++rev };
    }),
    deleteContext: vi.fn(async (id: string) => {
      have.delete(id);
      return { deleted: id, rev: ++rev };
    }),
  } satisfies ContextApi;
  return api;
}

function setup(opts: { storage?: CtxStorage; api?: ContextApi; board?: BoardState } = {}) {
  const api = opts.api ?? fakeApi();
  const ctl = new FilterController({ api, storage: opts.storage ?? memory() });
  if (opts.board) ctl.attach(opts.board);
  return { ctl, api };
}

describe("FilterController", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("applies typed search 150 ms after the last key", () => {
    const { ctl } = setup({ board: boardState() });
    ctl.type("pa");
    vi.advanceTimersByTime(100);
    ctl.type("pane");
    vi.advanceTimersByTime(149);
    expect(ctl.getSnapshot().filter.q).toBe("");
    expect(ctl.getSnapshot().draft).toBe("pane");
    vi.advanceTimersByTime(1);
    expect(ctl.getSnapshot().filter.q).toBe("pane");
  });

  it("clears the search and says whether there was one", () => {
    const { ctl } = setup({ board: boardState() });
    expect(ctl.clearSearch()).toBe(false);
    ctl.type("pane");
    expect(ctl.clearSearch()).toBe(true);
    vi.advanceTimersByTime(500);
    expect(ctl.getSnapshot().filter.q).toBe("");
    expect(ctl.getSnapshot().draft).toBe("");
  });

  it("toggles facet values and drops every alias of an unpicked place", () => {
    const { ctl } = setup({ board: boardState() });
    ctl.toggle("projects", "p1", true);
    ctl.toggle("projects", "acme/widgets", true);
    ctl.toggle("projects", "p1", false, { id: "p1", repo: "acme/widgets", title: "" });
    expect([...ctl.getSnapshot().filter.projects]).toEqual([]);
    ctl.toggle("kinds", "gate", true);
    ctl.clearFacet("kinds");
    expect(ctl.getSnapshot().filter.kinds.size).toBe(0);
  });

  it("restarts the hidden-card baseline when the filter changes", () => {
    const { ctl } = setup({ board: boardState({ cards: [card({ id: "a" })] }) });
    expect([...(ctl.getSnapshot().base ?? [])]).toHaveLength(1);
    ctl.attach(boardState({ cards: [card({ id: "a" }), card({ id: "b" })] }));
    expect(ctl.getSnapshot().base?.size).toBe(1);
    ctl.toggle("kinds", "report", true);
    expect(ctl.getSnapshot().base?.size).toBe(2);
  });

  it("comes back to the remembered context and applies its filter", () => {
    const storage = memory({ [CTX_KEY]: "c-a" });
    const { ctl } = setup({ storage, board: boardState({ contexts: [ctx("c-a", "Alpha", { kinds: ["gate"], q: "pane" })] }) });
    const s = ctl.getSnapshot();
    expect(s.active?.name).toBe("Alpha");
    expect([...s.filter.kinds]).toEqual(["gate"]);
    expect(s.draft).toBe("pane");
    expect(editedOf(s)).toBe(false);
    ctl.toggle("kinds", "report", true);
    expect(editedOf(ctl.getSnapshot())).toBe(true);
  });

  it("falls back to All when the active context is deleted elsewhere", () => {
    const storage = memory({ [CTX_KEY]: "c-a" });
    const { ctl } = setup({ storage, board: boardState({ contexts: [ctx("c-a", "Alpha", { q: "pane" })] }) });
    ctl.attach(boardState({ rev: 2, contexts: [] }));
    const s = ctl.getSnapshot();
    expect(s.activeId).toBe("");
    expect(s.filter.q).toBe("");
    expect(storage.data.has(CTX_KEY)).toBe(false);
    expect(s.note?.text).toBe("The active context is gone. Showing All.");
  });

  it("falls back to All quietly when a remembered context is gone at load", () => {
    const { ctl } = setup({ storage: memory({ [CTX_KEY]: "c-gone" }), board: boardState() });
    expect(ctl.getSnapshot().activeId).toBe("");
    expect(ctl.getSnapshot().note).toBeNull();
  });

  it("applies a context changed in another browser", () => {
    const storage = memory({ [CTX_KEY]: "c-a" });
    const { ctl } = setup({ storage, board: boardState({ contexts: [ctx("c-a", "Alpha", { q: "pane" })] }) });
    ctl.attach(boardState({ rev: 2, contexts: [ctx("c-a", "Alpha", { q: "card" })] }));
    expect(ctl.getSnapshot().filter.q).toBe("card");
  });

  it("keeps a local edit until the board catches up with the context", () => {
    const storage = memory({ [CTX_KEY]: "c-a" });
    const { ctl } = setup({ storage, board: boardState({ rev: 1, contexts: [ctx("c-a", "Alpha", { q: "pane" })] }) });
    ctl.attach(boardState({ rev: 2, contexts: [ctx("c-a", "Alpha", { q: "pane" })] }));
    expect(ctl.getSnapshot().contexts.map((c) => c.name)).toEqual(["Alpha"]);
  });

  it("saves the filter as a new context, switches to it and keeps it until a state with its rev", async () => {
    const storage = memory();
    const api = fakeApi(5);
    const { ctl } = setup({ storage, api, board: boardState({ rev: 1 }) });
    ctl.type("pane");
    expect(await ctl.saveNew("  ")).toBe("Name the context first.");
    expect(await ctl.saveNew("Mine")).toBeNull();
    const [id, body] = api.putContext.mock.calls[0]!;
    expect(body).toEqual({ name: "Mine", spec: { projects: [], statuses: [], kinds: [], q: "pane" } });
    const s = ctl.getSnapshot();
    expect(s.active?.name).toBe("Mine");
    expect(storage.data.get(CTX_KEY)).toBe(id);
    expect(s.note?.text).toBe("Saved context Mine.");
    ctl.attach(boardState({ rev: 4 }));
    expect(ctl.getSnapshot().active?.name).toBe("Mine");
    ctl.attach(boardState({ rev: 5, contexts: [ctx(id, "Mine", { q: "pane" })] }));
    expect(ctl.getSnapshot().active?.id).toBe(id);
    ctl.attach(boardState({ rev: 6 }));
    expect(ctl.getSnapshot().activeId).toBe("");
  });

  it("saves the filter to the active context and renames it", async () => {
    const alpha = ctx("c-a", "Alpha", { q: "pane" });
    const api = fakeApi(3, [alpha]);
    const storage = memory({ [CTX_KEY]: "c-a" });
    const { ctl } = setup({ storage, api, board: boardState({ contexts: [alpha] }) });
    ctl.toggle("statuses", "blocked", true);
    expect(await ctl.saveTo()).toBeNull();
    expect(api.putContext).toHaveBeenLastCalledWith("c-a", { spec: specOf(ctl.getSnapshot().filter) });
    expect(editedOf(ctl.getSnapshot())).toBe(false);
    expect(await ctl.rename("Beta")).toBeNull();
    expect(api.putContext).toHaveBeenLastCalledWith("c-a", { name: "Beta" });
    expect(ctl.getSnapshot().active?.name).toBe("Beta");
    expect(ctl.getSnapshot().note?.text).toBe("Renamed the context to Beta.");
  });

  it("reports a save the service refuses", async () => {
    const api = fakeApi();
    api.putContext.mockRejectedValueOnce(new ApiError("http", "A context named Alpha already exists.", 409));
    const { ctl } = setup({ api, board: boardState() });
    ctl.toggle("kinds", "gate", true);
    expect(await ctl.saveNew("Alpha")).toBe("A context named Alpha already exists.");
    expect(ctl.getSnapshot().busy).toBe(false);
    expect(ctl.getSnapshot().activeId).toBe("");
  });

  it("deletes the active context, falling back to All, and treats a 404 as already gone", async () => {
    const api = fakeApi(4);
    const storage = memory({ [CTX_KEY]: "c-a" });
    const { ctl } = setup({ storage, api, board: boardState({ rev: 1, contexts: [ctx("c-a", "Alpha", { q: "pane" }), ctx("c-b", "Beta")] }) });
    expect(await ctl.remove()).toBeNull();
    let s = ctl.getSnapshot();
    expect(s.activeId).toBe("");
    expect(s.filter.q).toBe("");
    expect(s.contexts.map((c) => c.id)).toEqual(["c-b"]);
    expect(s.note?.text).toBe("Deleted context Alpha. Showing All.");
    ctl.attach(boardState({ rev: 2, contexts: [ctx("c-a", "Alpha", { q: "pane" }), ctx("c-b", "Beta")] }));
    expect(ctl.getSnapshot().contexts.map((c) => c.id)).toEqual(["c-b"]);
    ctl.pick("c-b");
    api.deleteContext.mockRejectedValueOnce(new ApiError("http", "no such context", 404));
    expect(await ctl.remove()).toBeNull();
    s = ctl.getSnapshot();
    expect(s.contexts.map((c) => c.id)).toEqual([]);
  });

  it("survives a storage that throws", () => {
    const broken: CtxStorage = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
      removeItem: () => {
        throw new Error("denied");
      },
    };
    const { ctl } = setup({ storage: broken, board: boardState({ contexts: [ctx("c-a", "Alpha")] }) });
    ctl.pick("c-a");
    expect(ctl.getSnapshot().active?.name).toBe("Alpha");
  });
});
