import { describe, expect, it, vi } from "vitest";
import { card, fakeFetch, headersOf } from "../test/fixtures";
import { createBoardApi } from "./board";
import { CSRF_HEADER, isLoopbackHost, readCsrfToken } from "./csrf";
import { ApiError } from "./errors";
import { createHttpClient } from "./http";

describe("readCsrfToken", () => {
  it("reads the token from the inspan-csrf meta tag", () => {
    document.head.innerHTML = '<meta name="inspan-csrf" content="abc123">';
    expect(readCsrfToken()).toBe("abc123");
  });

  it("treats the unfilled template placeholder as no token", () => {
    document.head.innerHTML = '<meta name="inspan-csrf" content="{{CSRF}}">';
    expect(readCsrfToken()).toBe("");
  });

  it("returns an empty token when the page has no meta tag", () => {
    document.head.innerHTML = "";
    expect(readCsrfToken()).toBe("");
  });
});

describe("isLoopbackHost", () => {
  it.each(["localhost", "127.0.0.1", "127.4.5.6", "[::1]", "::1"])("treats %s as loopback", (host) => {
    expect(isLoopbackHost(host)).toBe(true);
  });

  it.each(["board.tail1234.ts.net", "192.168.1.5", "127.0.0.1.example.com"])("treats %s as remote", (host) => {
    expect(isLoopbackHost(host)).toBe(false);
  });
});

describe("createHttpClient", () => {
  it("sends the CSRF header and a JSON body on a mutating request", async () => {
    const f = fakeFetch(() => ({ status: 200, body: { ok: true } }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await expect(http.request("POST", "/api/x", { body: { a: 1 } })).resolves.toEqual({ ok: true });
    const call = f.calls[0];
    expect(call?.init.method).toBe("POST");
    expect(call?.init.credentials).toBe("same-origin");
    expect(call?.init.body).toBe('{"a":1}');
    expect(headersOf(call)[CSRF_HEADER]).toBe("tok");
    expect(headersOf(call)["Content-Type"]).toBe("application/json");
  });

  it("leaves the CSRF header off a GET and asks for a fresh copy", async () => {
    const f = fakeFetch(() => ({ status: 200, body: [] }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await http.get("/api/state");
    expect(headersOf(f.calls[0])[CSRF_HEADER]).toBeUndefined();
    expect(f.calls[0]?.init.cache).toBe("no-store");
    expect(f.calls[0]?.init.body).toBeUndefined();
  });

  it("surfaces the server's error message with its status", async () => {
    const f = fakeFetch(() => ({ status: 409, body: { error: "that name is taken" } }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    const err = await http.request("PUT", "/api/x", { body: {} }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ kind: "http", status: 409, message: "that name is taken" });
  });

  it("falls back to the HTTP status when the error body is not JSON", async () => {
    const f = fakeFetch(() => ({ status: 502, text: "<html>bad gateway</html>" }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await expect(http.get("/api/state")).rejects.toMatchObject({ kind: "http", status: 502, message: "HTTP 502" });
  });

  it("names a refused CSRF token so the page can ask for a reload", async () => {
    const f = fakeFetch(() => ({ status: 403, body: { error: "missing or wrong X-Inspan-CSRF token; reload the board" } }));
    const http = createHttpClient({ csrf: "old", loopback: true, fetch: f.fetch });
    await expect(http.request("POST", "/api/x", { body: {} })).rejects.toMatchObject({ kind: "csrf", status: 403 });
  });

  it("treats a remote 401 as an auth refusal and reports it", async () => {
    const onAuthFailure = vi.fn();
    const f = fakeFetch(() => ({ status: 401, body: { error: "pair this device", auth: { kind: "pairing" } } }));
    const http = createHttpClient({ csrf: "tok", loopback: false, fetch: f.fetch, onAuthFailure });
    await expect(http.get("/api/state")).rejects.toMatchObject({ kind: "auth", status: 401 });
    expect(onAuthFailure).toHaveBeenCalledTimes(1);
  });

  it("treats a remote 403 read as an auth refusal but a plain 403 mutation as an error", async () => {
    const f = fakeFetch(() => ({ status: 403, body: { error: "no" } }));
    const http = createHttpClient({ csrf: "tok", loopback: false, fetch: f.fetch });
    await expect(http.get("/api/state")).rejects.toMatchObject({ kind: "auth" });
    await expect(http.request("POST", "/api/x", { body: {} })).rejects.toMatchObject({ kind: "http" });
  });

  it("names a refused CSRF token on a remote read that carries it, without an auth refusal", async () => {
    const onAuthFailure = vi.fn();
    const f = fakeFetch(() => ({ status: 403, body: { error: "missing or wrong X-Inspan-CSRF token; reload the board" } }));
    const http = createHttpClient({ csrf: "old", loopback: false, fetch: f.fetch, onAuthFailure });
    await expect(http.get("/api/board/themes/openvsx/search?q=x", { csrf: true })).rejects.toMatchObject({ kind: "csrf", status: 403 });
    expect(onAuthFailure).not.toHaveBeenCalled();
  });

  it("treats a remote 403 mutation carrying auth details as an auth refusal", async () => {
    const f = fakeFetch(() => ({ status: 403, body: { error: "no", auth: { kind: "tailscale" } } }));
    const http = createHttpClient({ csrf: "tok", loopback: false, fetch: f.fetch });
    await expect(http.request("POST", "/api/x", { body: {} })).rejects.toMatchObject({ kind: "auth" });
  });

  it("never treats a loopback refusal as an auth refusal", async () => {
    const f = fakeFetch(() => ({ status: 401, body: { error: "no" } }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await expect(http.get("/api/state")).rejects.toMatchObject({ kind: "http", status: 401 });
  });

  it("reports a failed connection as a network error", async () => {
    const f = fakeFetch(() => ({ throws: new TypeError("Failed to fetch") }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await expect(http.get("/api/state")).rejects.toMatchObject({ kind: "network", status: 0 });
  });

  it("reports a reply cut off mid-body as a network error", async () => {
    const res = { ok: true, status: 202, text: () => Promise.reject(new TypeError("network error")) } as unknown as Response;
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: async () => res });
    await expect(http.request("POST", "/api/update", { body: {} })).rejects.toMatchObject({ kind: "network", status: 0 });
  });

  it.each(["AbortError", "TimeoutError"])("passes %s through untouched", async (name) => {
    const f = fakeFetch(() => ({ throws: new DOMException("aborted", name) }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await expect(http.get("/api/state")).rejects.toMatchObject({ name });
  });

  it("reports a successful reply that is not JSON as a parse error", async () => {
    const f = fakeFetch(() => ({ status: 200, text: "not json" }));
    const http = createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch });
    await expect(http.get("/api/state")).rejects.toMatchObject({ kind: "parse" });
  });
});

describe("createBoardApi", () => {
  it("answers, discusses and dismisses a card with its instance stamp", async () => {
    const f = fakeFetch(() => ({ status: 200, body: { ok: true } }));
    const api = createBoardApi(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch }));
    const c = card({ id: "a/b 1" });
    await api.answerCard(c, { text: "merge" });
    await api.discussCard(c, { text: "Why?" });
    await api.dismissCard(c);
    expect(f.calls.map((x) => x.url)).toEqual(["/api/cards/a%2Fb%201/answer", "/api/cards/a%2Fb%201/discuss", "/api/cards/a%2Fb%201/dismiss"]);
    expect(JSON.parse(String(f.calls[0]?.init.body))).toEqual({ text: "merge", at: c.at, token: c.token });
    expect(JSON.parse(String(f.calls[1]?.init.body))).toEqual({ text: "Why?", at: c.at, token: c.token });
    expect(JSON.parse(String(f.calls[2]?.init.body))).toEqual({ at: c.at, token: c.token });
  });

  it("snoozes and wakes a card with its instance stamp and a deadline", async () => {
    const f = fakeFetch(() => ({ status: 200, body: { ok: true } }));
    const api = createBoardApi(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch }));
    const c = card({ id: "c1" });
    await api.snoozeCard(c, "2026-12-01T11:00:00.000Z", "CI is green");
    await api.wakeCard(c);
    expect(f.calls.map((x) => x.url)).toEqual(["/api/cards/c1/snooze", "/api/cards/c1/wake"]);
    expect(JSON.parse(String(f.calls[0]?.init.body))).toEqual({ until: "2026-12-01T11:00:00.000Z", readyWhen: "CI is green", at: c.at, token: c.token });
    expect(JSON.parse(String(f.calls[1]?.init.body))).toEqual({ at: c.at, token: c.token });
    expect(f.calls.every((x) => x.init.signal instanceof AbortSignal)).toBe(true);
  });

  it("reads the snapshots from their routes", async () => {
    const f = fakeFetch(() => ({ status: 200, body: {} }));
    const api = createBoardApi(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch }));
    await api.state();
    const { signal } = new AbortController();
    await api.flow({ signal });
    await api.flow({ signal }, true);
    expect(f.calls[1]?.init.signal).toBe(signal);
    expect(f.calls[2]?.init.signal).toBe(signal);
    await api.usageStats("7d");
    expect(f.calls.map((x) => x.url)).toEqual(["/api/state", "/api/flow", "/api/flow?refresh=1", "/api/usage-stats?window=7d"]);
  });

  it("saves and clears a repository or project launch override with its revision", async () => {
    const f = fakeFetch(() => ({ status: 200, body: { modelsRev: 4 } }));
    const api = createBoardApi(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch }));
    const value = { mode: "model" as const, provider: "claudeAgent", model: "claude-opus-5-5", effort: "high" };
    await api.putRepoModel("ticket", "acme/widgets", value, 3, "s1");
    await api.clearRepoModel("worker", "acme/widgets", 3, null);
    await api.putProjectModel("worker", "p-widgets", { mode: "pool", pool: "opus" }, 3, null);
    await api.clearProjectModel("ticket", "p-widgets", 3, "s1");
    expect(f.calls.map((x) => [x.init.method, x.url])).toEqual([
      ["PUT", "/api/models/repos/ticket"],
      ["DELETE", "/api/models/repos/worker"],
      ["PUT", "/api/models/projects/worker"],
      ["DELETE", "/api/models/projects/ticket"],
    ]);
    expect(f.calls.map((x) => JSON.parse(String(x.init.body)))).toEqual([
      { repo: "acme/widgets", value, rev: 3, session: "s1" },
      { repo: "acme/widgets", rev: 3 },
      { project: "p-widgets", value: { mode: "pool", pool: "opus" }, rev: 3 },
      { project: "p-widgets", rev: 3, session: "s1" },
    ]);
    expect(f.calls.every((x) => headersOf(x)[CSRF_HEADER] === "tok")).toBe(true);
  });

  it("saves and deletes a context with the CSRF header", async () => {
    const f = fakeFetch(() => ({ status: 200, body: { rev: 3 } }));
    const api = createBoardApi(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch }));
    await api.putContext("c 1", { name: "Mine", spec: { projects: ["acme/widgets"], statuses: [], kinds: [], q: "pane" } });
    await api.deleteContext("c 1");
    expect(f.calls.map((x) => [x.init.method, x.url])).toEqual([
      ["PUT", "/api/contexts/c%201"],
      ["DELETE", "/api/contexts/c%201"],
    ]);
    expect(JSON.parse(String(f.calls[0]?.init.body))).toEqual({ name: "Mine", spec: { projects: ["acme/widgets"], statuses: [], kinds: [], q: "pane" } });
    expect(f.calls[1]?.init.body).toBeUndefined();
    expect(f.calls.every((x) => headersOf(x)[CSRF_HEADER] === "tok")).toBe(true);
  });
});
