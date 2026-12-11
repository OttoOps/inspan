import { BUILTIN_IDS } from "../theme/builtins";
import { checkTheme } from "../theme/resolve";
import { MODE_IDS } from "../theme/schema";
import { ApiError } from "./errors";
import type { BoardThemes } from "./generated/BoardThemes";
import type { OpenVsxInstall } from "./generated/OpenVsxInstall";
import type { OpenVsxInstallBody } from "./generated/OpenVsxInstallBody";
import type { OpenVsxSearch } from "./generated/OpenVsxSearch";
import type { ThemeDeleted } from "./generated/ThemeDeleted";
import type { ThemeDescribeBody } from "./generated/ThemeDescribeBody";
import type { ThemePickBody } from "./generated/ThemePickBody";
import type { ThemePicked } from "./generated/ThemePicked";
import type { ThemeSaved } from "./generated/ThemeSaved";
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
  list(): Promise<BoardThemes>;
  save(id: string, file: unknown, guard?: ThemeGuard): Promise<ThemeSaved>;
  remove(id: string, guard?: ThemeGuard, only?: { draft: true }): Promise<ThemeDeleted>;
  pick(choice: ThemeChoice, versions?: ThemeVersions): Promise<ThemePicked>;
  describe(body: ThemeDescribeBody): Promise<ThemeAsk>;
}

function refuseReserved(id: string, verb: "changed" | "deleted"): void {
  if (BUILTIN_IDS.includes(id)) throw new ApiError("http", `${id} is a built-in theme and cannot be ${verb}.`, 403, null);
  if ((MODE_IDS as readonly string[]).includes(id)) throw new ApiError("http", `${id} is a reserved theme id and cannot be ${verb}.`, 403, null);
}

function guardHeaders(guard: ThemeGuard | undefined): Record<string, string> | undefined {
  if (!guard) return undefined;
  return "create" in guard ? { "If-None-Match": "*" } : { "If-Match": `"${guard.version}"` };
}

export function createThemeClient(http: HttpClient): ThemeClient {
  const path = (id: string) => `/api/board/themes/${encodeURIComponent(id)}`;
  return {
    list: () => http.get<BoardThemes>("/api/board/themes"),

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

    pick(choice, versions) {
      const body: ThemePickBody = { version: THEME_PICK_VERSION, ...choice, ...(versions && Object.keys(versions).length > 0 ? { versions: { ...versions } } : {}) };
      return http.request<ThemePicked>("PUT", "/api/board/theme", { body, signal: AbortSignal.timeout(PICK_TIMEOUT_MS) });
    },

    describe(body) {
      return http.request<ThemeAsk>("POST", "/api/board/theme/describe", { body });
    },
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
