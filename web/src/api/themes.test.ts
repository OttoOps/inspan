import { describe, expect, it } from "vitest";
import { fakeFetch, headersOf } from "../test/fixtures";
import { CSRF_HEADER } from "./csrf";
import { createHttpClient } from "./http";
import { createThemeClient } from "./themes";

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

  it("deletes a library theme", async () => {
    const { themes, calls } = client(() => ({ status: 200, body: { deleted: "night", active: { light: null, dark: null }, rev: null } }));
    await themes.remove("night");
    expect([calls[0]?.url, calls[0]?.init.method]).toEqual(["/api/board/themes/night", "DELETE"]);
  });
});
