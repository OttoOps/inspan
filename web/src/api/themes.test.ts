import { describe, expect, it } from "vitest";
import { fakeFetch, headersOf } from "../test/fixtures";
import { CSRF_HEADER } from "./csrf";
import { createHttpClient } from "./http";
import { createOpenVsxClient, createThemeClient } from "./themes";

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
    expect(calls.map((c) => [c.url, c.init.method, JSON.parse(String(c.init.body))])).toEqual([
      ["/api/board/theme", "PUT", { version: 1, theme: "harbor" }],
      ["/api/board/theme", "PUT", { version: 1, light: "linen", dark: "harbor" }],
      ["/api/board/theme", "PUT", { version: 1, theme: null }],
    ]);
  });

  it("gives up on a pick the board does not answer in time", async () => {
    const { themes, calls } = client(() => ({ throws: new DOMException("signal timed out", "TimeoutError") }));
    await expect(themes.pick({ theme: "harbor" })).rejects.toMatchObject({ kind: "network" });
    expect(calls[0]?.init.signal).toBeInstanceOf(AbortSignal);
  });

  it("deletes a library theme", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: { deleted: "night", active: { light: null, dark: null }, rev: null } }));
    await themes.remove("night");
    expect([calls[0]?.url, calls[0]?.init.method]).toEqual(["/api/board/themes/night", "DELETE"]);
  });
});

describe("Open VSX client", () => {
  const openVsx = (reply: Parameters<typeof fakeFetch>[0]) => {
    const f = fakeFetch(reply);
    return { ovsx: createOpenVsxClient(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch })), calls: f.calls };
  };

  it("searches through the board with the query and offset only", async () => {
    const { ovsx, calls } = openVsx(() => ({ status: 200, body: { query: "night owl", offset: 16, nextOffset: null, results: [] } }));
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
