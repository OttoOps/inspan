import { describe, expect, it, vi } from "vitest";
import { fakeFetch, headersOf } from "../test/fixtures";
import { CSRF_HEADER } from "./csrf";
import { createHttpClient } from "./http";
import { ApiError } from "./errors";
import { createOpenVsxClient, createThemeClient, createThemeSessionClient, PICK_TIMEOUT_MS, staleBoard } from "./themes";

function client(reply: Parameters<typeof fakeFetch>[0]) {
  const f = fakeFetch(reply);
  return { themes: createThemeClient(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch })), calls: f.calls };
}

const night = { version: 1, name: " Harbor Night ", appearance: "dark", canvas: "#0e141b", accent: "#4ea1e8" };

describe("theme client", () => {
  it("lists the themes", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: { themes: [] } }));
    await themes.list();
    expect(calls[0]?.url).toBe("/api/board/themes");
    const stop = new AbortController();
    await themes.list({ signal: stop.signal });
    expect(calls[1]?.init.signal).toBe(stop.signal);
  });

  it("checks a theme as the server does, then saves the cleaned file", async () => {
    const { themes, calls } = client(() => ({ status: 201, body: { theme: { id: "night" }, active: { light: null, dark: null }, rev: null } }));
    await themes.save("night", night);
    expect(calls[0]?.url).toBe("/api/board/themes/night");
    expect(calls[0]?.init.method).toBe("PUT");
    expect(headersOf(calls[0])[CSRF_HEADER]).toBe("tok");
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ ...night, name: "Harbor Night" });
  });

  it("refuses a failing override with the role, the pair and the ratio, without a request", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: {} }));
    const dim = { ...night, colors: { text: "#333333" } };
    const err = await themes.save("dim", dim).catch((e: unknown) => e);
    expect(err).toMatchObject({ status: 400, message: expect.stringMatching(/^dark: text reaches [\d.]+:1 as text on canvas, needs 4.5:1/) });
    expect((err as { data: { refusals: { role: string; pair: string; min: number }[] } }).data.refusals[0]).toMatchObject({ role: "text", pair: "text on canvas", min: 4.5 });
    expect(calls).toHaveLength(0);
  });

  it("refuses to change or delete a built-in or reserved theme without a request", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: {} }));
    await expect(themes.save("harbor", night)).rejects.toMatchObject({ status: 403 });
    await expect(themes.save("system", night)).rejects.toMatchObject({ status: 403 });
    await expect(themes.remove("dispatch")).rejects.toMatchObject({ status: 403 });
    expect(calls).toHaveLength(0);
  });

  it("picks one theme, one per mode, or the default", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: { pick: null, previous: null, active: { light: null, dark: null }, rev: null } }));
    await themes.pick({ theme: "harbor" });
    await themes.pick({ light: "linen", dark: "harbor" });
    await themes.pick({ theme: null });
    const sent = calls.map((c) => [c.url, c.init.method, JSON.parse(String(c.init.body))] as const);
    const page = sent[0]?.[2].order.page as string;
    expect(page).toMatch(/^[0-9a-f]{32}$/);
    expect(sent).toEqual([
      ["/api/board/theme", "PUT", { version: 1, theme: "harbor", order: { page, seq: 1 } }],
      ["/api/board/theme", "PUT", { version: 1, light: "linen", dark: "harbor", order: { page, seq: 2 } }],
      ["/api/board/theme", "PUT", { version: 1, theme: null, order: { page, seq: 3 } }],
    ]);
  });

  it("numbers picks per client so two pages never share an order", async () => {
    const reply = () => ({ status: 200, body: { pick: null, previous: null, active: { light: null, dark: null }, rev: null } });
    const a = client(reply);
    const b = client(reply);
    await a.themes.pick({ theme: "harbor" });
    await b.themes.pick({ theme: "linen" });
    const order = (calls: typeof a.calls) => JSON.parse(String(calls[0]?.init.body)).order;
    expect(order(a.calls).seq).toBe(1);
    expect(order(b.calls).seq).toBe(1);
    expect(order(a.calls).page).not.toBe(order(b.calls).page);
  });

  it("reads the board's pick from a refusal of an older pick", async () => {
    const board = { error: "a newer theme pick from this page reached the board first; the board keeps that pick", pick: { light: "linen", dark: "linen" }, active: { light: "linen", dark: "linen" }, rev: "r7" };
    const { themes } = client(() => ({ status: 409, body: board }));
    const err = await themes.pick({ theme: "harbor" }).catch((e: unknown) => e);
    expect(err).toMatchObject({ status: 409, message: board.error });
    expect(staleBoard(err)).toEqual(board);
    expect(staleBoard(new ApiError("http", "the theme changed since it was read", 409, null))).toBeNull();
    expect(staleBoard(new ApiError("http", "busy", 503, board))).toBeNull();
  });

  it("says when a pick cannot reach the board", async () => {
    const { themes, calls } = client(() => ({ throws: new TypeError("Failed to fetch") }));
    const late = vi.fn();
    await expect(themes.pick({ theme: "harbor" }, undefined, late)).rejects.toMatchObject({ kind: "network" });
    expect(calls[0]?.init.signal).toBeUndefined();
    expect(late).not.toHaveBeenCalled();
  });

  it("gives up on a pick the board does not answer in time and says when its answer comes late", async () => {
    vi.useFakeTimers();
    try {
      let answer = (_: Response) => undefined as void;
      const fetch = vi.fn(() => new Promise<Response>((resolve) => (answer = resolve)));
      const themes = createThemeClient(createHttpClient({ csrf: "tok", loopback: true, fetch: fetch as unknown as typeof globalThis.fetch }));
      const late = vi.fn();
      const settled = themes.pick({ theme: "harbor" }, undefined, late).catch((e: unknown) => e);
      await vi.advanceTimersByTimeAsync(PICK_TIMEOUT_MS - 1);
      expect(fetch).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(await settled).toMatchObject({ kind: "network" });
      expect(late).not.toHaveBeenCalled();
      answer(new Response(JSON.stringify({ error: "stale", pick: null, active: { light: null, dark: null }, rev: null }), { status: 409, headers: { "Content-Type": "application/json" } }));
      await vi.waitFor(() => expect(late).toHaveBeenCalledTimes(1));
    } finally {
      vi.useRealTimers();
    }
  });

  it("deletes a library theme", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: { deleted: "night", active: { light: null, dark: null }, rev: null } }));
    await themes.remove("night");
    expect([calls[0]?.url, calls[0]?.init.method]).toEqual(["/api/board/themes/night", "DELETE"]);
  });
});

describe("theme session client", () => {
  function sessions(reply: Parameters<typeof fakeFetch>[0]) {
    const f = fakeFetch(reply);
    return { sessions: createThemeSessionClient(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch })), calls: f.calls };
  }

  it("starts a session, sends a follow-up to it, reads it and ends it", async () => {
    const { sessions: s, calls } = sessions(() => ({ status: 200, body: { id: "ts1a2b" } }));
    await s.start({ request: "warmer", basedOn: "harbor", theme: night });
    await s.send("ts1a2b", { request: "more contrast", revision: 1 });
    await s.get("ts1a2b");
    await s.end("ts1a2b");
    expect(calls.map((c) => [c.init.method ?? "GET", c.url])).toEqual([
      ["POST", "/api/board/theme/sessions"],
      ["POST", "/api/board/theme/sessions/ts1a2b/turns"],
      ["GET", "/api/board/theme/sessions/ts1a2b"],
      ["DELETE", "/api/board/theme/sessions/ts1a2b"],
    ]);
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ request: "warmer", basedOn: "harbor", theme: night });
    expect(JSON.parse(String(calls[1]?.init.body))).toEqual({ request: "more contrast", revision: 1 });
    expect(headersOf(calls[1])[CSRF_HEADER]).toBe("tok");
    expect(headersOf(calls[3])[CSRF_HEADER]).toBe("tok");
  });
});

describe("Open VSX client", () => {
  const openVsx = (reply: Parameters<typeof fakeFetch>[0]) => {
    const f = fakeFetch(reply);
    return { ovsx: createOpenVsxClient(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch })), calls: f.calls };
  };

  it("searches through the board with the query and offset only", async () => {
    const { ovsx, calls } = openVsx(() => ({ status: 200, body: { query: "night owl", offset: 16, nextOffset: null, fallback: false, results: [] } }));
    await ovsx.search("night owl & co", { offset: 16 });
    await ovsx.search("");
    expect(calls.map((c) => [c.url, c.init.method, headersOf(c)[CSRF_HEADER]])).toEqual([
      ["/api/board/themes/openvsx/search?q=night+owl+%26+co&offset=16", "GET", "tok"],
      ["/api/board/themes/openvsx/search?q=", "GET", "tok"],
    ]);
  });

  it("installs by namespace, name and version, with the CSRF token and nothing else", async () => {
    const { ovsx, calls } = openVsx(() => ({ status: 200, body: { namespace: "acme", name: "night", version: "1.0.0", themes: [] } }));
    const extra = { namespace: "acme", name: "night", version: "1.0.0", url: "https://evil.example/x.vsix" };
    await ovsx.install(extra);
    expect(calls[0]?.url).toBe("/api/board/themes/openvsx/install");
    expect(calls[0]?.init.method).toBe("POST");
    expect(headersOf(calls[0])[CSRF_HEADER]).toBe("tok");
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ namespace: "acme", name: "night", version: "1.0.0" });
  });

  it("passes a refusal through with its message", async () => {
    const { ovsx } = openVsx(() => ({ status: 422, body: { error: "the extension's license \"GPL-3.0\" is not on the allowlist" } }));
    await expect(ovsx.install({ namespace: "acme", name: "gpl", version: "1.0.0" })).rejects.toMatchObject({ status: 422, message: expect.stringContaining("GPL-3.0") });
  });
});
