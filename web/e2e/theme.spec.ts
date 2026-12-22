import { expect, test, type Page } from "@playwright/test";
import { themeCss, themeProperties } from "../src/theme/apply";
import { BUILTIN_THEMES, builtinTheme } from "../src/theme/builtins";
import { parseColor } from "../src/theme/color";
import { checkTheme, type ResolvedTheme } from "../src/theme/resolve";
import { boardState, pane, serveBoard, watchCsp } from "./board";
import { contrastMisses, serveParity, setPrefs } from "./parity";

const VIEWS = [
  { id: "dispatch", panes: ["needs", "issues", "prs"] },
  { id: "issues", panes: ["newIssues"] },
  { id: "queue", panes: ["flow", "graph"] },
  { id: "activity", panes: ["activity", "finished"] },
] as const;

function computed(value: string): string | null {
  const c = parseColor(value);
  return c && c.a >= 1 ? `rgb(${c.r}, ${c.g}, ${c.b})` : null;
}

async function dropUnseenWords(page: Page): Promise<void> {
  await page.evaluate(() => {
    for (const el of document.querySelectorAll<HTMLElement>(".app *")) {
      const s = getComputedStyle(el);
      if (s.position === "absolute" && s.clipPath === "inset(50%)") el.style.visibility = "hidden";
    }
  });
}

async function paintedColors(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const props = ["color", "backgroundColor", "borderTopColor", "borderRightColor", "borderBottomColor", "borderLeftColor", "outlineColor", "fill", "stroke", "caretColor", "boxShadow"] as const;
    const seen = new Set<string>();
    for (const el of [document.body, ...document.querySelectorAll(".app, .app *")]) {
      const s = getComputedStyle(el);
      if (s.display === "none" || s.visibility === "hidden") continue;
      for (const p of props) for (const m of s[p].matchAll(/rgba?\([^)]*\)/g)) seen.add(m[0]);
    }
    return [...seen];
  });
}

for (const preset of BUILTIN_THEMES.filter((t) => t.id !== "dispatch")) {
  for (const mode of ["dark", "light"] as const) {
    test(`applying ${preset.id} ${mode} through the CSSOM restyles the whole board`, async ({ page, isMobile }) => {
      test.skip(isMobile, "the theme swap is checked at desktop size");
      const csp = await watchCsp(page);
      await page.setViewportSize({ width: 1440, height: 900 });
      await setPrefs(page, mode, "dispatch");
      await serveParity(page);
      await page.goto("./");
      await expect(page.locator("html")).toHaveAttribute("data-theme", mode);

      const palette = preset.theme[mode];
      await page.evaluate((props) => {
        for (const [name, value] of props) document.documentElement.style.setProperty(name, value);
      }, themeProperties(palette));

      const dispatch = builtinTheme("dispatch")!.theme[mode];
      const own = new Set(Object.values(palette).map(computed));
      const stale = new Set(Object.values(dispatch).map(computed).filter((c): c is string => c !== null && !own.has(c)));

      await expect(page.locator("body")).toHaveCSS("background-color", computed(palette.canvas)!);
      await expect(page.locator(".top")).toHaveCSS("background-color", computed(palette.header)!);

      for (const v of VIEWS) {
        await page.locator("body").evaluate((b) => b.focus());
        await page.goto(`./#${v.id}`);
        await expect(page.locator(".app")).toHaveAttribute("data-view", v.id);
        for (const id of v.panes) await expect(pane(page, id)).toBeVisible();
        await page.waitForTimeout(150);
        const left = (await paintedColors(page)).filter((c) => stale.has(c));
        expect.soft(left, `${v.id}: dispatch colors still painted`).toEqual([]);
        await dropUnseenWords(page);
        expect.soft(await contrastMisses(page, ".app"), `${v.id}: contrast`).toEqual([]);
      }
      expect(await csp()).toEqual([]);
    });
  }
}

for (const mode of ["dark", "light"] as const) {
  test(`workspace ${mode} paints the skill drift button in its interrupt colors`, async ({ page, isMobile }) => {
    test.skip(isMobile, "the top bar is checked at desktop size");
    await setPrefs(page, mode, "workspace");
    const board = boardState();
    const skills = { present: true, release: "0.35.0", installed: "0.34.0", fix: "inspan skills update", fixes: ["inspan skills update"], missingSteps: [] };
    await serveBoard(page, { ...board, service: { ...board.service, version: "0.35.0", skills } });
    await page.goto("./");
    const drift = page.locator(".hbtn.drift-btn");
    await expect(drift).toBeVisible();
    const palette = builtinTheme("workspace")!.theme[mode];
    await expect(drift).toHaveCSS("color", computed(palette["header-interrupt"])!);
    await expect(drift).toHaveCSS("border-top-color", computed(palette["interrupt-fill"])!);
  });
}

const NIGHT_FILE = { version: 1, name: "Harbor Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8", colors: { surface: "#151f29" } };

function libraryTheme(): ResolvedTheme {
  const check = checkTheme("harbor-night", NIGHT_FILE, BUILTIN_THEMES.map((t) => t.id));
  if (!check.ok) throw new Error(JSON.stringify(check));
  return check.theme;
}

async function serveThemePick(page: Page, light: { id: string; theme: ResolvedTheme }, dark: { id: string; theme: ResolvedTheme }): Promise<void> {
  const css = themeCss(light.theme.light, dark.theme.dark);
  await page.route(/\/api\/board\/theme\.css/, (route) => route.fulfill({ status: 200, contentType: "text/css; charset=utf-8", body: css }));
  await page.route((url) => url.pathname === "/", async (route) => {
    const response = await route.fetch();
    const link = `<link rel="stylesheet" id="inspan-theme" href="/api/board/theme.css?rev=0a1b2c3d" data-light="${light.id}" data-dark="${dark.id}">`;
    const html = (await response.text()).replace('<meta name="inspan-theme" content="{{THEME}}">', link);
    await route.fulfill({ response, body: html });
  });
  await page.addInitScript(() => {
    requestAnimationFrame(() => {
      const root = document.documentElement;
      Object.assign(window, {
        __firstFrame: {
          theme: root.dataset.theme,
          canvas: getComputedStyle(root).getPropertyValue("--theme-canvas").trim(),
          color: document.querySelector('meta[name="theme-color"]')?.getAttribute("content"),
        },
      });
    });
  });
}

for (const [pref, skin, system, mode] of [
  ["light", "workspace", "dark", "light"],
  ["dark", "dispatch", "light", "dark"],
  ["system", "dispatch", "light", "light"],
  ["system", "workspace", "dark", "dark"],
] as const) {
  test(`a stored pick paints the first frame in ${pref} mode (${system} system) under the ${skin} skin`, async ({ page, isMobile }) => {
    test.skip(isMobile, "the first frame is checked at desktop size");
    const csp = await watchCsp(page);
    await page.emulateMedia({ colorScheme: system });
    await setPrefs(page, pref, skin);
    await serveParity(page);
    const linen = { id: "linen", theme: builtinTheme("linen")!.theme };
    const night = { id: "harbor-night", theme: libraryTheme() };
    await serveThemePick(page, linen, night);
    await page.goto("./");
    const palette = (mode === "light" ? linen : night).theme[mode];

    const first = await page.waitForFunction(() => (window as unknown as { __firstFrame?: unknown }).__firstFrame).then((h) => h.jsonValue());
    expect(first).toEqual({ theme: mode, canvas: palette.canvas, color: palette.header });
    await expect(page.locator("body")).toHaveCSS("background-color", computed(palette.canvas)!);
    await expect(page.locator(".top")).toHaveCSS("background-color", computed(palette.header)!);
    await expect(pane(page, "needs")).toBeVisible();
    expect(await page.evaluate(() => document.querySelector('meta[name="theme-color"]')?.getAttribute("content"))).toBe(palette.header);
    expect.soft(await contrastMisses(page, ".app"), "contrast").toEqual([]);
    expect(await csp()).toEqual([]);
  });
}
