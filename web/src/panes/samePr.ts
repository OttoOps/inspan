import { changeAt } from "./prs";

export interface PrAt {
  host: string;
  repo: string;
  n: string;
  gitlab: boolean | null;
}

export function prAtUrl(url: string | null | undefined): PrAt | null {
  const at = url ? changeAt(url) : null;
  return at && { host: at.host, repo: at.repo.toLowerCase(), n: String(at.number), gitlab: at.kind !== "pull" };
}

export function prAtRef(ref: string): PrAt {
  const cut = Math.max(0, ref.search(/[#!]\d+$/));
  const parts = ref.slice(0, cut).toLowerCase().split("/");
  const host = parts.length > 2 && parts[0]!.includes(".") ? parts.shift()! : "";
  return { host, repo: parts.join("/"), n: ref.slice(cut + 1), gitlab: ref[cut] === "!" ? true : host ? host !== "github.com" : null };
}

const full = (p: PrAt) => (p.host ? `${p.host}/${p.repo}` : p.repo);

const bare = (long: string, short: string) => !short || (!short.includes("/") && long.endsWith(`/${short}`));

export function samePr(a: PrAt, b: PrAt): boolean {
  if (a.n !== b.n || (a.host && b.host && a.host !== b.host)) return false;
  if (a.gitlab !== null && b.gitlab !== null && a.gitlab !== b.gitlab) return false;
  return a.repo === b.repo || full(a) === full(b) || bare(a.repo, b.repo) || bare(b.repo, a.repo);
}
