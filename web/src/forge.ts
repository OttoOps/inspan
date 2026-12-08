export interface ForgeLabel {
  name: string;
  change: string;
  sigil: string;
  subIssues: boolean;
}

export const GITHUB: ForgeLabel = { name: "GitHub", change: "PR", sigil: "#", subIssues: true };
export const GITLAB: ForgeLabel = { name: "GitLab", change: "MR", sigil: "!", subIssues: false };

const BY_TRACKER: Readonly<Record<string, ForgeLabel>> = { github: GITHUB, gitlab: GITLAB };

export interface ForgeItem {
  url?: string | null;
  tracker?: string | null;
}

function fromUrl(raw: string | null | undefined): ForgeLabel | null {
  if (!raw) return null;
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return null;
  }
  const host = u.hostname.toLowerCase();
  if (/\/-\/(?:merge_requests|issues|work_items|epics)\//.test(u.pathname) || host === "gitlab.com" || host.startsWith("gitlab.")) return GITLAB;
  if (host === "github.com") return GITHUB;
  return null;
}

export function forgeLabel(item: ForgeItem | string | null | undefined): ForgeLabel {
  const it = typeof item === "string" ? { url: item } : (item ?? {});
  return fromUrl(it.url) ?? BY_TRACKER[(it.tracker ?? "").toLowerCase()] ?? GITHUB;
}

export function isForgeUrl(url: string | null | undefined): boolean {
  return fromUrl(url) !== null;
}

export function changeNum(pr: { url?: string | null; number: number | string }): string {
  return `${forgeLabel(pr.url).sigil}${pr.number}`;
}

export function changeRef(pr: { url?: string | null; number: number | string }): string {
  return `${forgeLabel(pr.url).change} ${changeNum(pr)}`;
}

export const onForge = (item: ForgeItem | string | null | undefined) => `on ${forgeLabel(item).name}`;

export function forgeTag(item: ForgeItem | string | null | undefined): string {
  const f = forgeLabel(item);
  return f === GITHUB ? "" : ` on ${f.name}`;
}

export function gitlabIssueUrl(issue: string | null | undefined): string | null {
  const s = (issue ?? "").trim();
  if (/^https?:\/\/[^\s/]+\/[^\s]+\/-\/issues\/\d+$/i.test(s)) return s;
  const m = /^([^\s/#]+)\/([^\s/#]+(?:\/[^\s/#]+)+)#(\d+)$/.exec(s);
  return m && m[1]?.toLowerCase() !== "github.com" ? `https://${m[1]}/${m[2]}/-/issues/${m[3]}` : null;
}

export const FLOW_FORGE = GITHUB;
