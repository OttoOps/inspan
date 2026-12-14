import { BUILTIN_IDS } from "../theme/builtins";
import { checkTheme } from "../theme/resolve";
import { MODE_IDS } from "../theme/schema";
import { ApiError, isApiError } from "./errors";
import type { BoardThemes } from "./generated/BoardThemes";
import type { OpenVsxInstall } from "./generated/OpenVsxInstall";
import type { OpenVsxInstallBody } from "./generated/OpenVsxInstallBody";
import type { OpenVsxSearch } from "./generated/OpenVsxSearch";
import type { ThemeDeleted } from "./generated/ThemeDeleted";
import type { ThemeDescribeBody } from "./generated/ThemeDescribeBody";
import type { ThemePickBody } from "./generated/ThemePickBody";
import type { ThemePicked } from "./generated/ThemePicked";
import type { ThemeSaved } from "./generated/ThemeSaved";
import type { ThemeSession } from "./generated/ThemeSession";
import type { ThemeSessionDeleted } from "./generated/ThemeSessionDeleted";
import type { ThemeTurnBody } from "./generated/ThemeTurnBody";
import type { ThemeStale } from "./generated/ThemeStale";
import type { HttpClient } from "./http";

export const THEME_PICK_VERSION = 1;
export const PICK_TIMEOUT_MS = 10_000;

export type ThemeChoice = { theme: string | null } | { light: string | null; dark: string | null } | { light: string | null } | { dark: string | null };

export type ThemeGuard = { create: true } | { version: string };

export type ThemeVersions = Readonly<Record<string, string>>;

export interface ThemeAsk {
  id?: string;
  pending?: boolean;
  request?: string;
  thread?: string | null;
  link?: string | null;
  at?: string | null;
  since?: string | null;
}

export interface ThemeClient {
  list(options?: { signal?: AbortSignal }): Promise<BoardThemes>;
  save(id: string, file: unknown, guard?: ThemeGuard): Promise<ThemeSaved>;
  remove(id: string, guard?: ThemeGuard, only?: { draft: true }): Promise<ThemeDeleted>;
  pick(choice: ThemeChoice, versions?: ThemeVersions, late?: () => void): Promise<ThemePicked>;
  describe(body: ThemeDescribeBody): Promise<ThemeAsk>;
}

function refuseReserved(id: string, verb: "changed" | "deleted"): void {
  if (BUILTIN_IDS.includes(id)) throw new ApiError("http", `${id} is a built-in theme and cannot be ${verb}.`, 403, null);
  if ((MODE_IDS as readonly string[]).includes(id)) throw new ApiError("http", `${id} is a reserved theme id and cannot be ${verb}.`, 403, null);
}

export function staleBoard(e: unknown): ThemeStale | null {
  if (!isApiError(e) || e.status !== 409) return null;
  const data = e.data as Partial<ThemeStale> | null;
  return data && typeof data === "object" && data.active && typeof data.active === "object" ? (data as ThemeStale) : null;
}

function pageId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
}

function guardHeaders(guard: ThemeGuard | undefined): Record<string, string> | undefined {
  if (!guard) return undefined;
  return "create" in guard ? { "If-None-Match": "*" } : { "If-Match": `"${guard.version}"` };
}

export function createThemeClient(http: HttpClient): ThemeClient {
  const path = (id: string) => `/api/board/themes/${encodeURIComponent(id)}`;
  const page = pageId();
  let seq = 0;
  return {
    list: (options) => http.get<BoardThemes>("/api/board/themes", options?.signal ? { signal: options.signal } : undefined),

    async save(id, file, guard) {
      refuseReserved(id, "changed");
      const check = checkTheme(id, file, BUILTIN_IDS);
      if (!check.ok) {
        const lines = [...check.problems.map((p) => (p.path ? `${p.path}: ${p.message}` : p.message)), ...check.refusals.map((r) => r.message)];
        const more = lines.length > 1 ? ` (and ${lines.length - 1} more)` : "";
        throw new ApiError("http", `${lines[0] ?? "the theme was refused"}${more}`, 400, { problems: check.problems, refusals: check.refusals });
      }
      const headers = guardHeaders(guard);
      return http.request<ThemeSaved>("PUT", path(id), { body: check.file, ...(headers ? { headers } : {}) });
    },

    async remove(id, guard, only) {
      refuseReserved(id, "deleted");
      const headers = guardHeaders(guard);
      return http.request<ThemeDeleted>("DELETE", only?.draft ? `${path(id)}?draft` : path(id), headers ? { headers } : {});
    },

    pick(choice, versions, late) {
      seq += 1;
      const body: ThemePickBody = {
        version: THEME_PICK_VERSION,
        ...choice,
        ...(versions && Object.keys(versions).length > 0 ? { versions: { ...versions } } : {}),
        order: { page, seq },
      };
      const sent = http.request<ThemePicked>("PUT", "/api/board/theme", { body });
      return new Promise<ThemePicked>((resolve, reject) => {
        let gaveUp = false;
        const timer = setTimeout(() => {
          gaveUp = true;
          reject(new ApiError("network", "The board could not reach inspan.", 0, null));
        }, PICK_TIMEOUT_MS);
        const settle = (done: () => void) => {
          clearTimeout(timer);
          if (gaveUp) late?.();
          else done();
        };
        sent.then(
          (picked) => settle(() => resolve(picked)),
          (e: unknown) => settle(() => reject(e)),
        );
      });
    },

    describe(body) {
      return http.request<ThemeAsk>("POST", "/api/board/theme/describe", { body });
    },
  };
}

export interface ThemeSessionClient {
  start(body: ThemeDescribeBody): Promise<ThemeSession>;
  get(id: string, options?: { signal?: AbortSignal }): Promise<ThemeSession>;
  send(id: string, body: ThemeTurnBody): Promise<ThemeSession>;
  end(id: string): Promise<ThemeSessionDeleted>;
}

export function createThemeSessionClient(http: HttpClient): ThemeSessionClient {
  const path = (id: string) => `/api/board/theme/sessions/${encodeURIComponent(id)}`;
  return {
    start: (body) => http.request<ThemeSession>("POST", "/api/board/theme/sessions", { body }),
    get: (id, options) => http.get<ThemeSession>(path(id), options?.signal ? { signal: options.signal } : undefined),
    send: (id, body) => http.request<ThemeSession>("POST", `${path(id)}/turns`, { body }),
    end: (id) => http.request<ThemeSessionDeleted>("DELETE", path(id), {}),
  };
}

export interface OpenVsxClient {
  search(query: string, options?: { offset?: number; signal?: AbortSignal }): Promise<OpenVsxSearch>;
  install(extension: OpenVsxInstallBody, options?: { signal?: AbortSignal }): Promise<OpenVsxInstall>;
}

export function createOpenVsxClient(http: HttpClient): OpenVsxClient {
  return {
    search(query, { offset = 0, signal } = {}) {
      const params = new URLSearchParams({ q: query });
      if (offset > 0) params.set("offset", String(offset));
      return http.get<OpenVsxSearch>(`/api/board/themes/openvsx/search?${params.toString()}`, signal ? { signal, csrf: true } : { csrf: true });
    },

    install({ namespace, name, version }, { signal } = {}) {
      const body: OpenVsxInstallBody = { namespace, name, version };
      return http.request<OpenVsxInstall>("POST", "/api/board/themes/openvsx/install", signal ? { body, signal } : { body });
    },
  };
}
