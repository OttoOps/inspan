import { expect, test, type Page } from "@playwright/test";
import { themeProperties } from "../src/theme/apply";
import { BUILTIN_THEMES, builtinTheme } from "../src/theme/builtins";
import { parseColor } from "../src/theme/color";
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
