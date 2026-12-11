import { afterEach, describe, expect, it } from "vitest";
import { builtinTheme } from "./builtins";
import { createPainter, paintedRev, swapSheet, THEME_LINK } from "./paint";
import { cssVar } from "./roles";

const linen = builtinTheme("linen")!.theme;
const root = document.documentElement;
const link = () => document.querySelector<HTMLLinkElement>(`link#${THEME_LINK}`);
const links = () => [...document.head.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')];

function served(rev: string, light = "linen", dark = "linen"): HTMLLinkElement {
  const el = document.createElement("link");
  el.rel = "stylesheet";
  el.id = THEME_LINK;
  el.href = `/api/board/theme.css?rev=${rev}`;
  el.dataset.light = light;
  el.dataset.dark = dark;
  document.head.append(el);
  return el;
}

function loadNewest(event: "load" | "error" = "load"): void {
  links().at(-1)!.dispatchEvent(new Event(event));
}

afterEach(() => {
  root.removeAttribute("style");
  for (const el of links()) el.remove();
});

describe("paintedRev", () => {
  it("reads the revision of the linked theme stylesheet", () => {
    expect(paintedRev(document)).toBeNull();
    served("ab12");
    expect(paintedRev(document)).toBe("ab12");
  });
});

describe("swapSheet", () => {
  it("swaps the theme stylesheet only once the new one has loaded", async () => {
    const old = served("aaaa");
    const done = swapSheet(document, "bbbb", { light: "harbor", dark: "harbor" });
    expect(links()).toHaveLength(2);
    expect(link()).toBe(old);
    loadNewest();
    await done;
    expect(links()).toHaveLength(1);
    expect(link()!.getAttribute("href")).toBe("/api/board/theme.css?rev=bbbb");
    expect(link()!.dataset).toMatchObject({ light: "harbor", dark: "harbor" });
  });

  it("removes the stylesheet for the default theme", async () => {
    served("aaaa");
    await swapSheet(document, null, { light: null, dark: null });
    expect(links()).toEqual([]);
  });

  it("keeps the old stylesheet when the new one fails to load", async () => {
    const old = served("aaaa");
    const done = swapSheet(document, "bbbb", { light: "harbor", dark: "harbor" });
    loadNewest("error");
    await expect(done).rejects.toThrow("the theme stylesheet did not load");
    expect(links()).toEqual([old]);
  });

  it("lets only the newest of two overlapping swaps keep its stylesheet, and says which installed", async () => {
    served("aaaa");
    const first = swapSheet(document, "bbbb", { light: "linen", dark: "linen" });
    const second = swapSheet(document, null, { light: null, dark: null });
    expect(await second).toBe(true);
    expect(links().map((l) => l.getAttribute("href"))).toEqual(["/api/board/theme.css?rev=bbbb"]);
    loadNewest();
    expect(await first).toBe(false);
    expect(links()).toEqual([]);
  });

  it("removes every other painted theme stylesheet once the new one loads", async () => {
    served("aaaa");
    served("zzzz");
    const done = swapSheet(document, "bbbb", { light: "linen", dark: "linen" });
    links()
      .find((l) => l.getAttribute("href")?.endsWith("bbbb"))!
      .dispatchEvent(new Event("load"));
    await done;
    expect(links().map((l) => l.getAttribute("href"))).toEqual(["/api/board/theme.css?rev=bbbb"]);
  });

  it("points theme-color at the header the new stylesheet paints", async () => {
    const meta = document.createElement("meta");
    meta.name = "theme-color";
    meta.content = "#000000";
    document.head.append(meta);
    root.style.setProperty(cssVar("header"), "#123456");
    try {
      await swapSheet(document, null, { light: null, dark: null });
      expect(meta.content).toBe("#123456");
    } finally {
      meta.remove();
    }
  });

  it("relabels the same stylesheet without reloading it", async () => {
    const old = served("aaaa", "linen", "linen");
    await swapSheet(document, "aaaa", { light: "linen", dark: null });
    expect(links()).toEqual([old]);
    expect(old.dataset.dark).toBeUndefined();
  });
});

describe("theme painter", () => {
  it("previews through the CSSOM and restores the page on leave", () => {
    const painter = createPainter(document);
    painter.preview(linen, false);
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(linen.light.canvas);
    painter.restore();
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe("");
  });

  it("holds the preview through a commit until the new stylesheet loads", async () => {
    const painter = createPainter(document);
    painter.preview(linen, true);
    painter.hold(linen, true);
    painter.restore();
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(linen.dark.canvas);
    const done = painter.commit("cccc", { light: "linen", dark: "linen" });
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(linen.dark.canvas);
    loadNewest();
    await done;
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe("");
  });

  it("repaints the pending apply when a newer preview is cancelled", async () => {
    const harbor = builtinTheme("harbor")!.theme;
    const painter = createPainter(document);
    painter.hold(linen, true);
    const done = painter.commit("eeee", { light: "linen", dark: "linen" });
    painter.preview(harbor, true);
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(harbor.dark.canvas);
    painter.restore();
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(linen.dark.canvas);
    loadNewest();
    await done;
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe("");
  });

  it("clears a cancelled preview while a commit with no palette of its own is held", async () => {
    const painter = createPainter(document);
    painter.hold(null, true);
    const done = painter.commit("ffff", { light: null, dark: null });
    painter.preview(linen, true);
    painter.restore();
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe("");
    loadNewest();
    await done;
  });

  it("leaves a newer preview alone when a commit finishes", async () => {
    const painter = createPainter(document);
    painter.hold(null, false);
    const done = painter.commit("dddd", { light: "linen", dark: "linen" });
    painter.preview(linen, false);
    loadNewest();
    await done;
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(linen.light.canvas);
    painter.restore();
  });

  it("puts another painter's preview back when a commit finishes, and clears once it ends", async () => {
    const harbor = builtinTheme("harbor")!.theme;
    const importing = createPainter(document);
    const applying = createPainter(document);
    importing.preview(harbor, true);
    applying.hold(linen, true);
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(linen.dark.canvas);
    const done = applying.commit("gggg", { light: "linen", dark: "linen" });
    loadNewest();
    await done;
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe(harbor.dark.canvas);
    importing.restore();
    expect(root.style.getPropertyValue(cssVar("canvas"))).toBe("");
  });
});
