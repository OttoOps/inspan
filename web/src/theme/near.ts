import type { OpenVsxResult } from "../api/generated/OpenVsxResult";

const ALNUM = /[\p{Alphabetic}\p{N}]/u;
const SPLIT = /[^\p{Alphabetic}\p{N}]+/u;
export const MAX_QUERY = 100;

function overLimit(query: string): boolean {
  if (query.length <= MAX_QUERY) return false;
  let count = 0;
  for (const _ of query) if (++count > MAX_QUERY) return true;
  return false;
}

const typosAllowed = (len: number) => Math.floor(len / 4);

const words = (s: string): string[][] =>
  s
    .toLowerCase()
    .split(SPLIT)
    .filter((w) => w.length > 0)
    .map((w) => [...w]);

const joined = (s: string): string[] => [...s.toLowerCase()].filter((c) => ALNUM.test(c));

export function prefixDistance(q: readonly string[], whole: readonly string[]): number {
  const t = whole.slice(0, q.length + typosAllowed(q.length) + 1);
  const d = Array.from({ length: q.length + 1 }, (_, i) => Array.from({ length: t.length + 1 }, (_, j) => (i === 0 ? j : j === 0 ? i : 0)));
  for (let i = 1; i <= q.length; i++) {
    for (let j = 1; j <= t.length; j++) {
      const cost = q[i - 1] === t[j - 1] ? 0 : 1;
      let best = Math.min(d[i - 1]![j]! + 1, d[i]![j - 1]! + 1, d[i - 1]![j - 1]! + cost);
      if (i > 1 && j > 1 && q[i - 1] === t[j - 2] && q[i - 2] === t[j - 1]) best = Math.min(best, d[i - 2]![j - 2]! + 1);
      d[i]![j] = best;
    }
  }
  return Math.min(...d[q.length]!);
}

export function nearMatch(query: string, ext: Pick<OpenVsxResult, "displayName" | "name" | "namespace" | "description">): boolean {
  if (overLimit(query)) return false;
  const q = joined(query);
  if (q.length === 0) return false;
  const fields = [ext.displayName, ext.name, ext.namespace, ext.description];
  if (fields.some((f) => prefixDistance(q, joined(f)) <= typosAllowed(q.length))) return true;
  const tokens = fields.flatMap(words);
  return words(query).every((w) => tokens.some((t) => prefixDistance(w, t) <= typosAllowed(w.length)));
}
