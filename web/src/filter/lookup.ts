import { gitlabIssueUrl } from "../forge";
import type { Known } from "./match";

export interface Lookup {
  label: string;
  url: string | null;
  choices?: { label: string; url: string }[];
}

const MAX_CHOICES = 6;

const URL_REF = /^https?:\/\/(?:www\.)?github\.com\/([\w.-]+)\/([\w.-]+)\/(pull|issues)\/(\d+)\/?(?:[?#].*)?$/i;
const REPO_REF = /^([\w.-]+)\/([\w.-]+)#(\d+)$/;
const NUM_REF = /^#?(\d+)$/;
const REPO = /^[\w.-]+\/[\w.-]+$/;

export function gitlabRepos(tickets: readonly unknown[]): Set<string> {
  const out = new Set<string>();
  for (const it of tickets) {
    const t = it as { tracker?: unknown; repo?: unknown; issue?: unknown } | null;
    if (!t || typeof t.repo !== "string") continue;
    if (t.tracker === "gitlab" || (!t.tracker && typeof t.issue === "string" && gitlabIssueUrl(t.issue))) out.add(t.repo.toLowerCase());
  }
  return out;
}

export function reposOf(known: Known, skip: ReadonlySet<string> = new Set()): string[] {
  const out = new Map<string, string>();
  for (const p of known.values()) if (REPO.test(p.repo) && !skip.has(p.repo.toLowerCase())) out.set(p.repo.toLowerCase(), p.repo);
  return [...out.values()];
}

export function lookupOf(raw: string, repos: readonly string[]): Lookup | null {
  const q = raw.trim();
  let m = URL_REF.exec(q);
  if (m) return { label: `${m[1]}/${m[2]}#${m[4]}`, url: `https://github.com/${m[1]}/${m[2]}/${(m[3] ?? "").toLowerCase()}/${m[4]}` };
  m = REPO_REF.exec(q);
  if (m) return { label: q, url: `https://github.com/${m[1]}/${m[2]}/issues/${m[3]}` };
  m = NUM_REF.exec(q);
  if (!m) return null;
  const only = repos.length === 1 ? repos[0] : undefined;
  if (only) return { label: `${only}#${m[1]}`, url: `https://github.com/${only}/issues/${m[1]}` };
  const choices = repos.slice(0, MAX_CHOICES).map((r) => ({ label: `${r}#${m[1]}`, url: `https://github.com/${r}/issues/${m[1]}` }));
  return choices.length ? { label: `#${m[1]}`, url: null, choices } : { label: `#${m[1]}`, url: null };
}
