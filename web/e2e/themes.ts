import type { Page, Route } from "@playwright/test";
import { themeProperties } from "../src/theme/apply";
import { BUILTIN_IDS, builtinTheme } from "../src/theme/builtins";
import { parseColor } from "../src/theme/color";
import { checkTheme, type ResolvedTheme } from "../src/theme/resolve";
import type { ThemeFile } from "../src/theme/schema";

export type Pick = { light: string | null; dark: string | null } | null;

export const QUAY: ThemeFile = { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" };

export function resolved(id: string, file: unknown): ResolvedTheme {
  const check = checkTheme(id, file, BUILTIN_IDS);
  if (!check.ok) throw new Error(JSON.stringify(check));
  return check.theme;
}

export function quayTheme(): ResolvedTheme {
  return resolved("quay-night", QUAY);
}

export function rgb(value: string): string {
  const c = parseColor(value)!;
  return `rgb(${c.r}, ${c.g}, ${c.b})`;
}

export class FakeThemes {
  picks: unknown[] = [];
  saves: { id: string; file: unknown }[] = [];
  removes: string[] = [];
  library = new Map<string, ThemeFile>([["quay-night", QUAY]]);
  versions = new Map<string, string>([["quay-night", "v0"]]);
  guards: { method: string; id: string; ifMatch: string | null; ifNoneMatch: string | null }[] = [];
  private edits = 0;
  private writes = 0;

  constructor(public pick: Pick) {}

  themeOf(id: string): ResolvedTheme {
    const file = this.library.get(id);
    return file ? resolved(id, file) : builtinTheme(id)!.theme;
  }

  rev(): string | null {
    return this.pick ? `${this.pick.light}.${this.pick.dark}${this.edits ? `.${this.edits}` : ""}` : null;
  }

  css(): string {
    return (["dark", "light"] as const)
      .map((mode) => {
        const id = this.pick?.[mode];
        if (!id) return "";
        const props = themeProperties(this.themeOf(id)[mode]).map(([name, value]) => `  ${name}: ${value};\n`).join("");
        return `html:root[data-layout][data-theme="${mode}"] {\n${props}}\n`;
      })
      .join("");
  }

  active() {
    return { light: this.pick?.light ?? null, dark: this.pick?.dark ?? null };
  }

  stored() {
    return [...this.library].map(([id, file]) => ({ id, name: file.name, file, updatedAt: "2026-12-01T00:00:00Z", version: this.versions.get(id) ?? "v0" }));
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
          themes: this.stored(),
          pick: this.pick,
          active: this.active(),
          rev: this.rev(),
          discarded: [],
        },
      }),
    );
    await page.route(/\/api\/board\/themes\/[^/?]+$/, (route) => this.theme(route));
    await page.route(/\/api\/board\/theme$/, (route) => this.put(route));
    await page.route((url) => url.pathname === "/", async (route) => {
      const response = await route.fetch();
      const rev = this.rev();
      const data = (["light", "dark"] as const).map((mode) => (this.pick?.[mode] ? ` data-${mode}="${this.pick[mode]}"` : "")).join("");
      const link = rev ? `<link rel="stylesheet" id="inspan-theme" href="/api/board/theme.css?rev=${rev}"${data}>` : "";
      await route.fulfill({ response, body: (await response.text()).replace('<meta name="inspan-theme" content="{{THEME}}">', link) });
    });
  }

  private async theme(route: Route): Promise<void> {
    const request = route.request();
    const id = decodeURIComponent(new URL(request.url()).pathname.split("/").at(-1)!);
    const headers = request.headers();
    const ifMatch = headers["if-match"] ?? null;
    const ifNoneMatch = headers["if-none-match"] ?? null;
    this.guards.push({ method: request.method(), id, ifMatch, ifNoneMatch });
    const stale = (ifNoneMatch === "*" && this.library.has(id)) || (ifMatch !== null && ifMatch !== `"${this.versions.get(id)}"`);
    if (stale) return route.fulfill({ status: 412, json: { error: `the theme "${id}" changed since it was read; reload the themes and try again` } });
    if (request.method() === "DELETE") {
      this.removes.push(id);
      if (this.pick?.light === id || this.pick?.dark === id) {
        return route.fulfill({ status: 400, json: { error: `"${id}" is the board's picked theme; pick another theme before deleting it` } });
      }
      this.library.delete(id);
      this.versions.delete(id);
      return route.fulfill({ status: 200, json: { deleted: id, active: this.active(), rev: this.rev() } });
    }
    const file = request.postDataJSON() as ThemeFile;
    this.saves.push({ id, file });
    const check = checkTheme(id, file, BUILTIN_IDS);
    if (!check.ok) {
      const lines = [...check.problems.map((p) => p.message), ...check.refusals.map((r) => r.message)];
      return route.fulfill({ status: 400, json: { error: lines[0], problems: check.problems, refusals: check.refusals } });
    }
    const created = !this.library.has(id);
    this.library.set(id, check.file);
    this.writes += 1;
    const version = `w${this.writes}`;
    this.versions.set(id, version);
    if (this.pick?.light === id || this.pick?.dark === id) this.edits += 1;
    await route.fulfill({
      status: created ? 201 : 200,
      json: { theme: { id, name: check.file.name, file: check.file, updatedAt: "2026-12-09T00:00:00Z", version }, active: this.active(), rev: this.rev() },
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
