import { expect, test, type Page, type Route } from "@playwright/test";
import { themeProperties } from "../src/theme/apply";
import { BUILTIN_IDS, builtinTheme } from "../src/theme/builtins";
import { parseColor } from "../src/theme/color";
import { checkTheme, type ResolvedTheme } from "../src/theme/resolve";
import type { ThemeFile } from "../src/theme/schema";

export type Pick = { light: string | null; dark: string | null } | null;

export interface Proposal {
  thread: string | null;
  basedOn: string | null;
  at: string;
}

export interface DescribeAsk {
  request: string;
  basedOn?: string | null;
  theme: unknown;
}

export type FakeAgent = (ask: DescribeAsk) => ThemeFile | null;

export const QUAY: ThemeFile = { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" };

export const T3_STEPS = {
  switchTheme: 2,
  followSystemFromDark: 1,
  followSystemFromLight: 2,
  importOpenVsx: 6,
  importDroppedFile: 5,
  importChosenFile: 6,
  importPaste: 6,
  customize: 5,
  customizeWithAiInPlace: 1,
  customizeWithAiFromScratch: 2,
  revertUnsavedEdit: 1,
  revertToDefault: 2,
  revertToPrevious: 2,
} as const;

export type ThemeTask = keyof typeof T3_STEPS;

export class Steps {
  count = 0;
  private started = 0;

  async take<T>(act: () => Promise<T>): Promise<T> {
    if (this.count === 0) this.started = performance.now();
    this.count += 1;
    return act();
  }

  measure(task: string, board: number): void {
    expect(this.count).toBe(board);
    const ms = Math.round(performance.now() - this.started);
    const t3 = task in T3_STEPS ? T3_STEPS[task as ThemeTask] : "none";
    test.info().annotations.push({ type: "theme-steps", description: `${task}: board ${board}, T3 ${t3}, ${ms} ms` });
  }

  atOrUnderT3(task: ThemeTask, board: number): void {
    this.measure(task, board);
    expect(board).toBeLessThanOrEqual(T3_STEPS[task]);
  }
}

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
  orders: { page: string; seq: number }[] = [];
  saves: { id: string; file: unknown }[] = [];
  removes: string[] = [];
  library = new Map<string, ThemeFile>([["quay-night", QUAY]]);
  versions = new Map<string, string>([["quay-night", "v0"]]);
  guards: { method: string; id: string; ifMatch: string | null; ifNoneMatch: string | null }[] = [];
  proposals = new Map<string, Proposal>();
  asks: DescribeAsk[] = [];
  agent: FakeAgent | null = null;
  agentDelay = 300;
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
    return [...this.library].map(([id, file]) => {
      const proposal = this.proposals.get(id);
      return { id, name: file.name, file, updatedAt: "2026-12-01T00:00:00Z", version: this.versions.get(id) ?? "v0", ...(proposal ? { proposal } : {}) };
    });
  }

  propose(file: ThemeFile, proposal: Proposal): string {
    const check = checkTheme("draft", file, BUILTIN_IDS);
    if (!check.ok) throw new Error(`the fake agent proposed a failing theme: ${JSON.stringify(check)}`);
    const base = file.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "draft";
    let id = base;
    for (let n = 2; this.library.has(id) || BUILTIN_IDS.includes(id); n += 1) id = `${base}-${n}`;
    this.library.set(id, check.file);
    this.writes += 1;
    this.versions.set(id, `p${this.writes}`);
    this.proposals.set(id, proposal);
    return id;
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
    await page.route(/\/api\/board\/themes\/[^/?]+(\?[^/]*)?$/, (route) => this.theme(route));
    await page.route(/\/api\/board\/theme$/, (route) => this.put(route));
    await page.route(/\/api\/board\/theme\/describe$/, (route) => this.describe(route));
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
      if (new URL(request.url()).searchParams.has("draft") && !this.proposals.has(id)) {
        return route.fulfill({ status: 412, json: { error: `the theme "${id}" is no longer a draft; it was applied or saved since it was read` } });
      }
      this.removes.push(id);
      this.proposals.delete(id);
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
    this.proposals.delete(id);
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

  private async describe(route: Route): Promise<void> {
    const ask = route.request().postDataJSON() as DescribeAsk;
    this.asks.push(ask);
    const n = this.asks.length;
    const at = new Date(Date.UTC(2026, 11, 10, 10, n, 0)).toISOString().replace(/\.\d+Z$/, "Z");
    const thread = `th-ask-${n}`;
    const agent = this.agent;
    if (agent) {
      setTimeout(() => {
        const file = agent(ask);
        if (file) this.propose(file, { thread, basedOn: ask.basedOn ?? null, at: at.replace(/00Z$/, "05Z") });
      }, this.agentDelay);
    }
    await route.fulfill({ status: 200, json: { id: `q${n}`, question: `Theme: ${ask.request}`, thread, link: `https://app.t3.codes/threads/p/${thread}`, status: "running", at, since: at } });
  }

  private async put(route: Route): Promise<void> {
    const { order, ...body } = route.request().postDataJSON() as {
      theme?: string | null;
      light?: string | null;
      dark?: string | null;
      versions?: Record<string, string>;
      order?: { page: string; seq: number };
    };
    if (order) {
      const last = this.orders.filter((o) => o.page === order.page).at(-1);
      if (last && order.seq <= last.seq) {
        const error = "a newer theme pick from this page reached the board first; the board keeps that pick";
        return route.fulfill({ status: 409, json: { error, pick: this.pick, active: this.active(), rev: this.rev() } });
      }
    }
    const named = [body.theme, body.light, body.dark].filter((id): id is string => typeof id === "string");
    for (const [id, version] of Object.entries(body.versions ?? {})) {
      if (!named.includes(id)) return route.fulfill({ status: 400, json: { error: `versions names "${id}", which the pick does not` } });
      if (this.versions.get(id) !== version) return route.fulfill({ status: 412, json: { error: `the theme "${id}" changed since it was previewed; reload the themes and try again` } });
    }
    this.picks.push(body);
    if (order) this.orders.push(order);
    for (const id of [body.theme, body.light, body.dark]) if (id) this.proposals.delete(id);
    const previous = this.pick;
    const previousVersions = Object.fromEntries(
      [previous?.light, previous?.dark].flatMap((id) => (id && this.library.has(id) ? [[id, this.versions.get(id) ?? "v0"]] : [])),
    );
    const next =
      "theme" in body
        ? { light: body.theme ?? null, dark: body.theme ?? null }
        : { light: "light" in body ? (body.light ?? null) : (previous?.light ?? null), dark: "dark" in body ? (body.dark ?? null) : (previous?.dark ?? null) };
    this.pick = next.light === null && next.dark === null ? null : next;
    await route.fulfill({ status: 200, json: { pick: this.pick, previous, ...(Object.keys(previousVersions).length ? { previousVersions } : {}), active: this.active(), rev: this.rev() } });
  }
}
