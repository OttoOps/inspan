import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { SettingsView } from "../api/generated/SettingsView";
import { NOT_NUMBER, type JsonObj } from "./conf";
import { ConfModel, type ConfEnv } from "./model";

const DEFAULTS: JsonObj = {
  board: { feed: 200, runtimeMode: null, remote: { mode: "off", allowUsers: [] } },
  maxTicketsTotal: 6,
  maxConcurrentRuns: 4,
  link: { down: 10, miss: 3, stall: 30 },
};

function settingsView(file: JsonObj = {}, over: Partial<SettingsView> = {}): SettingsView {
  return { path: "/home/me/.config/inspan/config.json", revision: "r1", file, values: {}, defaults: DEFAULTS, running: {}, restart: [], errors: [], ...over };
}

function model(view: SettingsView = settingsView(), env: Partial<ConfEnv> = {}) {
  const full: ConfEnv = {
    get: vi.fn(async () => view),
    save: vi.fn(async () => ({ revision: "r2", restart: [], warnings: [] })),
    pools: vi.fn(async () => ({ pools: [] })),
    refreshModels: vi.fn(),
    flowChanged: vi.fn(),
    activeConf: () => undefined,
    ...env,
  };
  const m = new ConfModel(full);
  m.apply(view);
  m.isOpen = true;
  return { m, env: full };
}

describe("ConfModel edits", () => {
  it("marks invalid whole numbers without losing the draft or rejecting fractional holds", async () => {
    const { m, env } = model();
    m.commit(["board", "undoSecs"], 61);
    m.commit(["board", "settleAfterHours"], -1);
    m.commit(["board", "feed"], 7.5);
    m.commit(["maxHoldMinutes"], 1.5);
    expect(m.problems()).toEqual(expect.arrayContaining([
      { field: "board.undoSecs", message: "Enter 60 or less." },
      { field: "board.settleAfterHours", message: "Enter 0 or more." },
      { field: "board.feed", message: "Enter a whole number." },
    ]));
    await m.save();
    expect(env.save).not.toHaveBeenCalled();
    expect(m.shown(["board", "settleAfterHours"])).toBe(-1);
    m.commit(["board", "undoSecs"], 60);
    m.commit(["board", "settleAfterHours"], 0);
    m.commit(["board", "feed"], 8);
    expect(m.problems()).toEqual([]);
    await m.save();
    expect(env.save).toHaveBeenCalledOnce();
  });

  it("unsets a value typed back to its default when the file never set it", () => {
    const { m } = model();
    m.commit(["board", "feed"], 100);
    expect(m.draft).toEqual({ board: { feed: 100 } });
    expect(m.dirty()).toBe(true);
    expect(m.status()).toBe("Unsaved changes.");
    m.commit(["board", "feed"], 200);
    expect(m.draft).toEqual({});
    expect(m.dirty()).toBe(false);
  });

  it("keeps a default the file sets on purpose", () => {
    const { m } = model(settingsView({ board: { feed: 100 } }));
    m.commit(["board", "feed"], 200);
    expect(m.draft).toEqual({ board: { feed: 200 } });
  });

  it("names the keys that need a restart once saved", () => {
    const { m } = model();
    m.commit(["maxConcurrentRuns"], 8);
    m.commit(["board", "remote", "mode"], "pairing");
    expect(m.status()).toBe("Unsaved changes. Needs a restart after you save: maxConcurrentRuns, board.remote.");
  });

  it("tracks edited sections even when a new board object spans multiple panels", () => {
    const { m } = model();
    m.set(["board", "runtimeMode"], "auto");
    expect(m.modifiedSections(m.fields())).toEqual(new Set(["launches"]));
    m.set(["board", "feed"], 123);
    m.set(["harness"], "t3");
    expect(m.modifiedSections(m.fields())).toEqual(new Set(["launches", "board", "json"]));
    expect(m.status()).toContain("Needs a restart after you save: harness.");
    m.resetDraft();
    expect(m.modifiedSections(m.fields())).toEqual(new Set());
  });

  it("holds a field that isn't a number until it is fixed", () => {
    const { m } = model();
    m.markBad(["board", "feed"], NOT_NUMBER);
    expect(m.status()).toBe("Fix 1 field before you save.");
    expect(m.problems()).toEqual([{ field: "board.feed", message: NOT_NUMBER }]);
    expect(m.dirty()).toBe(true);
    m.commit(["board", "feed"], 5);
    expect(m.status()).toBe("Unsaved changes.");
  });

  it("drops a server error once its field is edited", () => {
    const { m } = model(settingsView({}, { errors: [{ field: "board.feed", message: "too small" }] }));
    expect(m.problems()).toEqual([{ field: "board.feed", message: "too small" }]);
    m.commit(["board", "undoSecs"], 3);
    expect(m.errors).toHaveLength(1);
    m.commit(["board", "feed"], 50);
    expect(m.errors).toEqual([]);
  });

  it("can't edit a file that is a list where it needs an object", () => {
    const { m } = model(settingsView({ board: [1] }));
    expect(m.draft).toBeNull();
    expect(m.notes()[0]).toMatchObject({ head: "This file can't be edited here.", retry: "Check again" });
  });
});

describe("ConfModel pools", () => {
  const pools: JsonObj = { fast: { driver: "codex", model: "gpt", members: [{ instanceId: "a" }, { instanceId: "b", model: "x" }] } };

  it("renames a pool, moves board references and sends the rename", async () => {
    const { m, env } = model(settingsView({ pools, board: { pool: "fast" } }));
    m.openRename("fast");
    m.typeRename("quick");
    expect(m.renameHeld()).toBe(true);
    m.submitRename("fast");
    expect(Object.keys(m.draft?.pools as JsonObj)).toEqual(["quick"]);
    expect(m.draft?.board).toEqual({ pool: "quick" });
    expect(m.said).toBe("Pool fast renamed to quick. Save to apply, or discard changes to bring the old name back.");
    await m.save();
    expect(env.save).toHaveBeenCalledWith({ revision: "r1", file: { pools: { quick: pools.fast }, board: { pool: "quick" } }, renames: { fast: "quick" } });
    expect(env.refreshModels).toHaveBeenCalled();
  });

  it("refuses an empty or taken pool name", () => {
    const { m } = model(settingsView({ pools: { ...pools, slow: { members: [] } } }));
    m.addPool();
    expect(m.newPoolMsg).toBe("Give the pool a name.");
    m.typeNewPool("slow");
    m.addPool();
    expect(m.newPoolMsg).toBe("A pool with that name exists.");
    m.typeNewPool("new");
    m.addPool();
    expect(getPools(m).new).toEqual({ members: [{ instanceId: "" }] });
    expect(m.focusReq).toEqual({ sec: "pools", key: "pools.new.driver" });
  });

  it("moves members and keeps their order", () => {
    const { m } = model(settingsView({ pools }));
    m.moveMember("fast", 1, "up", 2);
    expect((getPools(m).fast as JsonObj).members).toEqual([{ instanceId: "b", model: "x" }, { instanceId: "a" }]);
    m.moveMember("fast", 0, "up", 2);
    expect(((getPools(m).fast as JsonObj).members as JsonObj[])[0]).toEqual({ instanceId: "b", model: "x" });
  });

  it("gives members their own model when mixed, and brings back the pool's when switched off untouched", () => {
    const { m } = model(settingsView({ pools }));
    m.models = { providers: [{ id: "a", driver: "codex" }] };
    m.setMixed("fast", true);
    expect(getPools(m).fast).toEqual({ mixed: true, members: [{ instanceId: "a", model: "gpt" }, { instanceId: "b", model: "x" }] });
    m.setMixed("fast", false);
    expect(getPools(m).fast).toEqual({ driver: "codex", model: "gpt", members: [{ instanceId: "a" }, { instanceId: "b" }] });
    m.setMixed("fast", true);
    expect(getPools(m).fast).toEqual({ mixed: true, members: [{ instanceId: "a", model: "gpt" }, { instanceId: "b", model: "x" }] });
  });

  it("won't save while a new pool name or a rename waits", async () => {
    const { m, env } = model(settingsView({ pools }));
    m.commit(["board", "feed"], 1);
    m.typeNewPool("half");
    await m.save();
    expect(env.save).not.toHaveBeenCalled();
    expect(m.tab).toBe("pools");
    expect(m.newPoolMsg).toBe("Add the pool or clear its name before you save.");
    m.typeNewPool("");
    m.openRename("fast");
    m.typeRename("other");
    await m.save();
    expect(env.save).not.toHaveBeenCalled();
    expect(m.renameMsg).toBe("Rename the pool or cancel before you save.");
  });
});

function getPools(m: ConfModel): JsonObj {
  return m.draft?.pools as JsonObj;
}

describe("ConfModel save", () => {
  it("reports a restart, warnings and an unapplied save", async () => {
    const { m } = model(settingsView({}, { restart: [] }), {
      get: vi.fn(async () => settingsView({ maxConcurrentRuns: 9 }, { revision: "r2", restart: ["maxConcurrentRuns"] })),
      save: vi.fn(async () => ({ revision: "r2", restart: ["maxConcurrentRuns"], warnings: ["Heads up."] })),
    });
    m.commit(["maxConcurrentRuns"], 9);
    await m.save();
    expect(m.said).toBe("Saved. Waiting for a restart: maxConcurrentRuns.");
    expect(m.warnings).toEqual(["Heads up."]);
    expect(m.alertText).toBe("Heads up.");
    expect(m.notes().map((n) => n.head)).toContain("Saved and waiting for a restart: maxConcurrentRuns.");
  });

  it("turns a 409 into a stale file that can't be saved over", async () => {
    const changed = settingsView({ board: { feed: 1 } }, { revision: "r9" });
    const get = vi.fn(async () => changed);
    const { m } = model(settingsView(), { get, save: vi.fn(async () => Promise.reject(new ApiError("http", "stale", 409))) });
    m.commit(["board", "feed"], 7);
    await m.save();
    await vi.waitFor(() => expect(get).toHaveBeenCalled());
    await vi.waitFor(() => expect(m.stale?.changed).toEqual(["board"]));
    expect(m.said).toBe("Not saved. The file changed on disk.");
    expect(m.canSave()).toBe(false);
    expect(m.notes()[0]).toMatchObject({ head: "The file changed on disk since you opened it.", text: "Your edits can't be saved over it. Changed there: board. Copy what you need from All keys (JSON) first.", load: true });
  });

  it("shows a 422's field errors as rejected and keeps the draft", async () => {
    const err = new ApiError("http", "invalid config", 422, { error: "invalid config", errors: [{ field: "board.feed", message: "must be 1 or more" }] });
    const { m } = model(settingsView(), { save: vi.fn(async () => Promise.reject(err)) });
    m.commit(["board", "feed"], 0);
    await m.save();
    expect(m.rejected).toBe(true);
    expect(m.said).toBe("Not saved.");
    expect(m.notes()[0]).toMatchObject({ head: "Not saved. The file is unchanged.", errors: [{ field: "board.feed", message: "must be 1 or more" }] });
    expect(m.draft).toEqual({ board: { feed: 0 } });
    expect(m.focusReq).toMatchObject({ sec: "board" });
  });

  it("can't tell whether a save with no answer landed", async () => {
    const { m } = model(settingsView(), { save: vi.fn(async () => Promise.reject(new ApiError("network", "Failed to fetch", 0))) });
    m.commit(["board", "feed"], 3);
    await m.save();
    expect(m.saveError).toBe("No answer from the service, so the save may or may not have landed: Failed to fetch");
    expect(m.said).toBe("Save not confirmed.");
  });

  it("stops at the ticket cap before it sends", async () => {
    const { m, env } = model();
    m.commit(["maxActiveWork"], 9);
    await m.save();
    expect(env.save).not.toHaveBeenCalled();
    expect(m.alertText).toBe("Not saved. Execution slots (9) must not exceed the ticket cap (6). Lower them or raise the ticket cap.");
    expect(m.tab).toBe("flow");
  });

  it("tells the board to reload the flow when the flow block changed", async () => {
    const { m, env } = model();
    m.commit(["flow", "maxTickets"], 2);
    await m.save();
    expect(env.flowChanged).toHaveBeenCalled();
  });
});

describe("ConfModel drafts kept across sign-in", () => {
  function stashed(file: JsonObj, edit: (m: ConfModel) => void) {
    const { m } = model(settingsView(file));
    edit(m);
    return m.stash();
  }

  async function back(view: SettingsView, s: ReturnType<ConfModel["stash"]>) {
    const takeStash = vi.fn(() => s);
    const { m } = model(view, { takeStash });
    await m.refresh();
    return { m, takeStash };
  }

  it("keeps a clash with the disk through a second refused session", async () => {
    const first = stashed({ board: { feed: 150 } }, (m) => m.commit(["board", "feed"], 120));
    const disk = settingsView({ board: { feed: 130 } }, { revision: "r2" });
    const { m } = await back(disk, first);
    expect(m.stale).not.toBeNull();
    expect(m.canSave()).toBe(false);
    await m.refresh();
    expect(m.stale).not.toBeNull();
    const second = m.stash();
    expect(second?.stale).toEqual(["board.feed"]);
    const again = await back(disk, second);
    expect(again.m.stale).not.toBeNull();
    expect(again.m.canSave()).toBe(false);
  });

  it("keeps a whole new section in clash when the disk added the same section", async () => {
    const first = stashed({}, (m) => m.commit(["board", "feed"], 120));
    const disk = settingsView({ board: { remote: { mode: "pairing" } } }, { revision: "r2" });
    const { m } = await back(disk, first);
    expect(m.stale).not.toBeNull();
    const second = m.stash();
    expect(second?.stale).toEqual(["board"]);
    const again = await back(disk, second);
    expect(again.m.stale).not.toBeNull();
    expect(again.m.canSave()).toBe(false);
  });

  it("keeps the clash but no edits once an edit looks like a secret", async () => {
    const first = stashed({ board: { feed: 150 } }, (m) => m.commit(["board", "feed"], 120));
    const disk = settingsView({ board: { feed: 130 } }, { revision: "r2" });
    const { m } = await back(disk, first);
    m.commit(["launch", "note"], "sk-abcdefghijklmnop");
    const second = m.stash();
    expect(second).toMatchObject({ edits: [], stale: ["board.feed"], secret: true });
    const again = await back(disk, second);
    expect(again.m.draft).toEqual({ board: { feed: 130 } });
    expect(again.m.stale).not.toBeNull();
    expect(again.m.canSave()).toBe(false);
    expect(again.m.status()).toBe("Your unsaved changes from before you signed in were not kept: some may hold a secret.");
  });

  it("drops a typed rename whose pool is gone from the file", async () => {
    const first = stashed({ pools: { fast: { instances: ["claude-1"] } } }, (m) => {
      m.openRename("fast");
      m.typeRename("quick");
    });
    const { m } = await back(settingsView({ pools: {} }, { revision: "r2" }), first);
    expect(m.renaming).toBeNull();
    expect(m.renameText).toBe("");
  });

  it("waits for a readable file before it takes the draft", async () => {
    const first = stashed({ board: { feed: 150 } }, (m) => m.commit(["board", "feed"], 120));
    let view = settingsView(undefined, { file: null } as Partial<SettingsView>);
    const takeStash = vi.fn(() => first);
    const { m } = model(view, { takeStash, get: vi.fn(async () => view) });
    await m.refresh();
    expect(takeStash).not.toHaveBeenCalled();
    view = settingsView({ board: { feed: 150 } }, { revision: "r2" });
    await m.refresh();
    expect(takeStash).toHaveBeenCalledTimes(1);
    expect(m.draft).toEqual({ board: { feed: 120 } });
  });

  it("brings back a pool name typed but not yet confirmed", async () => {
    const file: JsonObj = { pools: { fast: { instances: ["claude-1"] } } };
    const first = stashed(file, (m) => {
      m.openRename("fast");
      m.typeRename("quick");
    });
    expect(first).toMatchObject({ renaming: "fast", renameText: "quick" });
    const { m } = await back(settingsView(file), first);
    expect(m.renaming).toBe("fast");
    expect(m.renameText).toBe("quick");
    expect(m.dirty()).toBe(true);
  });
});
