import type { BoardContext } from "../api/generated/BoardContext";
import type { ContextSpec } from "../api/generated/ContextSpec";
import { PHASES, projectLabel, type Filter, type Known } from "./match";

export const CTX_KEY = "t3board.context";

export interface Spec {
  projects: string[];
  statuses: string[];
  kinds: string[];
  q: string;
}

export function normSpec(spec: ContextSpec | Spec | null | undefined): Spec {
  const list = (v: readonly unknown[] | null | undefined) => [...new Set((v ?? []).map(String))].sort();
  return { projects: list(spec?.projects), statuses: list(spec?.statuses), kinds: list(spec?.kinds), q: String(spec?.q ?? "").trim() };
}

export const specKey = (spec: ContextSpec | Spec | null | undefined) => JSON.stringify(normSpec(spec));

export function specOf(f: Filter): Spec {
  return { projects: [...f.projects], statuses: [...f.statuses], kinds: [...f.kinds], q: f.q };
}

export function filterOf(spec: ContextSpec | Spec | null | undefined): Filter {
  const n = normSpec(spec);
  return { projects: new Set(n.projects), statuses: new Set(n.statuses), kinds: new Set(n.kinds), q: n.q };
}

export function describeSpec(spec: ContextSpec | Spec, known: Known): string {
  const n = normSpec(spec);
  const said: string[] = [];
  if (n.projects.length) said.push(`Project: ${n.projects.map((v) => projectLabel(v, known)).join(", ")}`);
  if (n.statuses.length) said.push(`Status: ${n.statuses.map((v) => PHASES.find((p) => p[0] === v)?.[1] ?? v).join(", ")}`);
  if (n.kinds.length) said.push(`Card kind: ${n.kinds.join(", ")}`);
  if (n.q) said.push(`Search: ${n.q}`);
  return said.join("; ") || "No filter";
}

export function sortContexts(list: readonly BoardContext[]): BoardContext[] {
  return [...list].sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()) || (a.id < b.id ? -1 : 1));
}

export function newContextId(): string {
  return `c${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;
}

export interface CtxStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export function browserStorage(): CtxStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export function readActive(storage: CtxStorage | null): string {
  try {
    return storage?.getItem(CTX_KEY) ?? "";
  } catch {
    return "";
  }
}

export function writeActive(storage: CtxStorage | null, id: string): void {
  try {
    if (id) storage?.setItem(CTX_KEY, id);
    else storage?.removeItem(CTX_KEY);
  } catch {
    return;
  }
}
