import { expect, test, type Browser, type Page, type Route } from "@playwright/test";
import { themeProperties } from "../src/theme/apply";
import { BUILTIN_IDS, builtinTheme } from "../src/theme/builtins";
import { parseColor } from "../src/theme/color";
import { checkTheme, type ResolvedTheme } from "../src/theme/resolve";
import { boardState, serveBoard, watchCsp } from "./board";
import { setPrefs } from "./parity";

type Pick = { light: string | null; dark: string | null } | null;

const QUAY = { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" } as const;

function quayTheme(): ResolvedTheme {
  const check = checkTheme("quay-night", QUAY, BUILTIN_IDS);
  if (!check.ok) throw new Error(JSON.stringify(check));
  return check.theme;
}

function themeOf(id: string): ResolvedTheme {
  return id === "quay-night" ? quayTheme() : builtinTheme(id)!.theme;
}

function rgb(value: string): string {
  const c = parseColor(value)!;
  return `rgb(${c.r}, ${c.g}, ${c.b})`;
}

class FakeThemes {
  picks: unknown[] = [];
  constructor(public pick: Pick) {}

  rev(): string | null {
    return this.pick ? `${this.pick.light}.${this.pick.dark}` : null;
  }

  css(): string {
    return (["dark", "light"] as const)
      .map((mode) => {
        const id = this.pick?.[mode];
        if (!id) return "";
        const props = themeProperties(themeOf(id)[mode]).map(([name, value]) => `  ${name}: ${value};\n`).join("");
        return `html:root[data-layout][data-theme="${mode}"] {\n${props}}\n`;
      })
      .join("");
  }

  active() {
    return { light: this.pick?.light ?? null, dark: this.pick?.dark ?? null };
  }

  async serve(page: Page): Promise<void> {
    await page.route(/\/api\/board\/theme\.css/, (route) => route.fulfill({ status: 200, contentType: "text/css; charset=utf-8", body: this.css() }));
    await page.route(/\/api\/board\/themes(\?.*)?$/, (route) =>
      route.fulfill({
        status: 200,
        json: {
          version: 1,
          defaultTheme: "dispatch",
          maxThemes: 50,
          builtins: [],
          themes: [{ id: "quay-night", name: QUAY.name, file: QUAY, updatedAt: "2026-12-01T00:00:00Z" }],
          pick: this.pick,
          active: this.active(),
          rev: this.rev(),
          discarded: [],
        },
      }),
    );
    await page.route(/\/api\/board\/theme$/, (route) => this.put(route));
    await page.route((url) => url.pathname === "/", async (route) => {
      const response = await route.fetch();
      const rev = this.rev();
      const data = (["light", "dark"] as const).map((mode) => (this.pick?.[mode] ? ` data-${mode}="${this.pick[mode]}"` : "")).join("");
      const link = rev ? `<link rel="stylesheet" id="inspan-theme" href="/api/board/theme.css?rev=${rev}"${data}>` : "";
      await route.fulfill({ response, body: (await response.text()).replace('<meta name="inspan-theme" content="{{THEME}}">', link) });
    });
  }

  private async put(route: Route): Promise<void> {
    const body = route.request().postDataJSON() as { theme?: string | null; light?: string | null; dark?: string | null };
    this.picks.push(body);
    const previous = this.pick;
    const next =
      "theme" in body
        ? { light: body.theme ?? null, dark: body.theme ?? null }
        : { light: "light" in body ? (body.light ?? null) : (previous?.light ?? null), dark: "dark" in body ? (body.dark ?? null) : (previous?.dark ?? null) };
    this.pick = next.light === null && next.dark === null ? null : next;
    await route.fulfill({ status: 200, json: { pick: this.pick, previous, active: this.active(), rev: this.rev() } });
  }
}

async function seedMode(page: Page, mode: "dark" | "light") {
  await page.addInitScript((m) => {
    try {
      if (!localStorage.getItem("t3board.theme")) localStorage.setItem("t3board.theme", m);
      localStorage.setItem("t3board.layout", "dispatch");
    } catch {
      return;
    }
  }, mode);
}

async function openBoard(page: Page, pick: Pick, mode: "dark" | "light" = "dark", shared?: FakeThemes) {
  const csp = await watchCsp(page);
  await setPrefs(page, mode, "dispatch");
  await serveBoard(page, boardState());
  const themes = shared ?? new FakeThemes(pick);
  await themes.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  await page.locator("body").evaluate((b) => b.focus());
  return { themes, csp };
}

async function openPicker(page: Page) {
  await page.keyboard.press("Shift+T");
  const dialog = page.getByRole("dialog", { name: "Themes" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("option", { name: QUAY.name })).toBeVisible();
  expect(await page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'))).toBe(true);
  return dialog;
}

async function highlight(page: Page, name: string) {
  const options = page.getByRole("dialog", { name: "Themes" }).locator('[role="option"]');
  const names = (await options.locator(".tp-name").allTextContents()).map((n) => n.replace(/(Dispatch|Workspace)$/, ""));
  const want = names.indexOf(name);
  if (want < 0) throw new Error(`no option ${name} in ${names.join(", ")}`);
  const at = await options.evaluateAll((els) => els.findIndex((el) => el.getAttribute("aria-selected") === "true"));
  for (let i = at; i !== want; i += want > i ? 1 : -1) await page.keyboard.press(want > i ? "ArrowDown" : "ArrowUp");
  await expect(options.nth(want)).toHaveAttribute("aria-selected", "true");
}

async function noSideScroll(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
}

const body = (page: Page) => page.locator("body");
const dispatchCanvas = (mode: "dark" | "light" = "dark") => rgb(builtinTheme("dispatch")!.theme[mode].canvas);

test("switches the theme in two keyboard steps and paints from the new pick", async ({ page }) => {
  const { themes, csp } = await openBoard(page, null);
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  const dialog = await openPicker(page);
  await noSideScroll(page);
  const box = await dialog.boundingBox();
  const width = page.viewportSize()!.width;
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(width);
  await highlight(page, "Linen");
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "Themes" })).toBeFocused();
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("href", "/api/board/theme.css?rev=linen.linen");
  expect(themes.picks).toEqual([{ version: 1, theme: "linen" }]);
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("linen")!.theme.dark.canvas));
  expect(await page.evaluate(() => document.documentElement.getAttribute("style") ?? "")).not.toContain("--theme-");
  await expect(page.getByRole("status").filter({ hasText: "Theme: Linen." })).toBeVisible();
  await noSideScroll(page);
  expect(await csp()).toEqual([]);
});

test("previews the highlighted theme and restores the current one on Escape", async ({ page }) => {
  const { themes } = await openBoard(page, null, "light");
  await openPicker(page);
  await highlight(page, QUAY.name);
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().light.canvas));
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Themes" })).toBeHidden();
  await expect(page.getByRole("button", { name: "Themes" })).toBeFocused();
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas("light"));
  expect(themes.picks).toEqual([]);
});

test("Undo in one step restores a per-mode pick", async ({ page }) => {
  const { themes } = await openBoard(page, { light: "linen", dark: "quay-night" });
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().dark.canvas));
  await openPicker(page);
  await highlight(page, "Fjord");
  await page.keyboard.press("Enter");
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("fjord")!.theme.dark.canvas));
  await expect(page.getByRole("status").filter({ hasText: "Theme: Fjord." })).toBeVisible();
  expect(themes.picks).toEqual([{ version: 1, theme: "fjord" }]);
  await page.evaluate(() => {
    const dock = document.createElement("div");
    dock.className = "nc-toast-dock";
    dock.innerHTML = '<p class="nc-alert nc-toast is-done">Sent merge to widgets#10.</p>';
    document.querySelector(".app")!.append(dock);
  });
  const undo = page.getByRole("button", { name: "Undo" });
  const at = (await undo.boundingBox())!;
  expect(await page.evaluate(([x, y]) => document.elementFromPoint(x!, y!)?.textContent, [at.x + at.width / 2, at.y + at.height / 2])).toBe("Undo");
  await page.keyboard.press("Tab");
  await expect(undo).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Restored the previous theme.")).toBeVisible();
  expect(themes.picks).toHaveLength(2);
  expect(themes.picks.at(-1)).toEqual({ version: 1, light: "linen", dark: "quay-night" });
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-light", "linen");
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().dark.canvas));
  await expect(page.getByRole("button", { name: "Themes" })).toBeFocused();
});

test("reverts to the default in two steps", async ({ page }) => {
  const { themes } = await openBoard(page, { light: "linen", dark: "linen" });
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("linen")!.theme.dark.canvas));
  await openPicker(page);
  await highlight(page, "Default");
  await page.keyboard.press("Enter");
  await expect(page.locator("link#inspan-theme")).toHaveCount(0);
  expect(themes.picks).toEqual([{ version: 1, theme: null }]);
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  await expect(page.getByRole("status").filter({ hasText: "Theme: Default." })).toBeVisible();
});

async function anotherBrowser(browser: Browser, page: Page, themes: FakeThemes, mode: "dark" | "light") {
  const context = await browser.newContext({ viewport: page.viewportSize(), isMobile: false });
  const other = await context.newPage();
  await seedMode(other, mode);
  await serveBoard(other, boardState());
  await themes.serve(other);
  await other.goto("./");
  await expect(other.locator(".top")).toBeVisible();
  return { other, context };
}

test("follows the system in two steps, and t and the picker stay in step", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await openBoard(page, null);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("button", { name: "Themes" }).click();
  const dialog = page.getByRole("dialog", { name: "Themes" });
  await dialog.getByRole("group", { name: "Mode" }).getByRole("radio", { name: "System" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(dialog.getByRole("radio", { name: "System" })).toBeChecked();
  expect(await page.evaluate(() => localStorage.getItem("t3board.theme"))).toBe("system");
  await noSideScroll(page);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await page.keyboard.press("t");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.keyboard.press("Shift+T");
  await expect(page.getByRole("dialog", { name: "Themes" }).getByRole("group", { name: "Mode" }).getByRole("radio", { name: "Dark" })).toBeChecked();
});

test("picks a light theme alone, keeps it after a reload, and shows it in another browser", async ({ page, browser }) => {
  const themes = new FakeThemes({ light: "linen", dark: "linen" });
  await seedMode(page, "dark");
  await serveBoard(page, boardState());
  await themes.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  await page.locator("body").evaluate((b) => b.focus());
  const dialog = await openPicker(page);
  const target = dialog.getByRole("group", { name: "Theme for" });
  await expect(target.getByRole("radio", { name: "Both modes" })).toBeChecked();
  await target.getByRole("radio", { name: "Light" }).click();
  await dialog.getByRole("combobox", { name: "Search themes" }).focus();
  await highlight(page, QUAY.name);
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().light.canvas));
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  expect(themes.picks).toEqual([{ version: 1, light: "quay-night" }]);
  await expect(page.getByRole("status").filter({ hasText: "Light theme: Quay Night." })).toBeVisible();
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("linen")!.theme.dark.canvas));
  expect(await page.evaluate(() => document.documentElement.getAttribute("style") ?? "")).not.toContain("--theme-");

  await page.reload();
  await expect(page.locator(".top")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-light", "quay-night");
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("linen")!.theme.dark.canvas));
  await page.locator("body").evaluate((b) => b.focus());
  await page.keyboard.press("t");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().light.canvas));
  await openPicker(page);
  await expect(page.getByRole("option", { name: /^Quay Night\s*, current for light mode$/ })).toBeVisible();
  await expect(page.getByRole("option", { name: /^Linen\s*, current for dark mode$/ })).toBeVisible();
  await noSideScroll(page);

  const { other, context } = await anotherBrowser(browser, page, themes, "dark");
  await expect(other.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(body(other)).toHaveCSS("background-color", rgb(builtinTheme("linen")!.theme.dark.canvas));
  await other.locator("body").evaluate((b) => b.focus());
  await other.keyboard.press("t");
  await expect(body(other)).toHaveCSS("background-color", rgb(quayTheme().light.canvas));
  await context.close();
  expect(await page.evaluate(() => localStorage.getItem("t3board.theme"))).toBe("light");

  await page.keyboard.press("Escape");
  const again = await openPicker(page);
  await again.getByRole("group", { name: "Theme for" }).getByRole("radio", { name: "Light" }).click();
  await again.getByRole("combobox", { name: "Search themes" }).focus();
  await highlight(page, "Default");
  await page.keyboard.press("Enter");
  expect(themes.picks.at(-1)).toEqual({ version: 1, light: null });
  await expect(page.locator("link#inspan-theme")).not.toHaveAttribute("data-light", /./);
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", "linen");
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas("light"));
});

