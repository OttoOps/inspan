import type { LaunchOverrideRole, ModelChoice, ModelsView, RepoOverride, T3Project } from "../api/board";

export type Tracker = "github" | "gitlab" | "jira";

export interface IssueRef {
  tracker: Tracker;
  host: string | null;
  scope: string;
  key: string;
  port: number | null;
  label: string;
  site?: string | null;
}

export const LAUNCH_FORMS =
  "Launch takes owner/repo#41, a GitHub or GitLab issue URL, PROJ-123 or a Jira URL, or a T3 project name with an issue number, such as widgets issue 41 or widgets#41.";

const isGhName = (s: string) => !!s && /^[A-Za-z0-9._-]+$/.test(s);
const isPathSeg = (s: string) => isGhName(s) && s !== "." && s !== "..";

function isTrackerHost(s: string): boolean {
  if (!s) return false;
  if (s[0] === "[" && s[s.length - 1] === "]") return /^\[[0-9a-fA-F:]+\]$/.test(s);
  return s.split(".").every((lbl) => /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/.test(lbl));
}

function positiveInt(s: string): string | null {
  return /^\d+$/.test(s) && /[1-9]/.test(s) ? s.replace(/^0+/, "") : null;
}

const U64_MAX = "18446744073709551615";

function jiraKey(raw: string): { scope: string; key: string } | null {
  const i = raw.indexOf("-");
  if (i < 2) return null;
  const proj = raw.slice(0, i);
  const num = raw.slice(i + 1);
  if (!/^[A-Za-z][A-Za-z0-9_]+$/.test(proj) || !/^[1-9]\d*$/.test(num)) return null;
  if (num.length > U64_MAX.length || (num.length === U64_MAX.length && num > U64_MAX)) return null;
  const scope = proj.toUpperCase();
  return { scope, key: `${scope}-${num}` };
}

function httpUrl(s: string): { host: string; webPort: number; authority: string; parts: string[] } | null {
  try {
    const u = new URL(s);
    if ((u.protocol !== "http:" && u.protocol !== "https:") || u.username || u.password || !u.hostname) return null;
    const webPort = u.port ? Number(u.port) : u.protocol === "https:" ? 443 : 80;
    const host = u.hostname.toLowerCase();
    const http = u.protocol === "http:";
    const authority = (http ? "http://" : "") + (webPort === (http ? 80 : 443) ? host : `${host}:${webPort}`);
    return { host, webPort, authority, parts: u.pathname.split("/").filter(Boolean) };
  } catch {
    return null;
  }
}

export function parseIssueRef(raw: string): IssueRef | null {
  const s = String(raw || "")
    .trim()
    .replace(/\/+$/, "");
  if (!s || /\s/.test(s)) return null;
  if (!s.includes("://") && !/^github\.com\//i.test(s) && s.includes("#")) {
    const i = s.indexOf("#");
    const n = positiveInt(s.slice(i + 1));
    if (!n) return null;
    const parts = s.slice(0, i).split("/");
    if (parts.length === 2 && isGhName(parts[0]!) && isGhName(parts[1]!)) {
      return { tracker: "github", host: "github.com", scope: `${parts[0]}/${parts[1]}`, key: n, port: 443, label: `${parts[1]}#${n}` };
    }
    if (parts.length >= 3 && isTrackerHost(parts[0]!) && parts[0]!.toLowerCase() !== "github.com" && parts.slice(1).every(isPathSeg)) {
      return { tracker: "gitlab", host: parts[0]!.toLowerCase(), scope: parts.slice(1).join("/"), key: n, port: 443, label: `${parts[parts.length - 1]}#${n}` };
    }
    return null;
  }
  const noWww = s.replace(/^https?:\/\//i, "").replace(/^www\./i, "");
  if (/^github\.com\//i.test(noWww)) {
    const parts = noWww
      .slice("github.com/".length)
      .split(/[?#]/)[0]!
      .split("/")
      .filter(Boolean);
    if (parts.length >= 4 && (parts[2] === "issues" || parts[2] === "pull") && isGhName(parts[0]!) && isGhName(parts[1]!)) {
      const n = positiveInt(parts[3]!);
      if (n) return { tracker: "github", host: "github.com", scope: `${parts[0]}/${parts[1]}`, key: n, port: 443, label: `${parts[1]}#${n}` };
    }
    return null;
  }
  if (/^https?:\/\//i.test(s)) {
    const u = httpUrl(s);
    if (!u || u.host === "github.com" || u.host === "www.github.com") return null;
    const { host, webPort, authority, parts } = u;
    if (parts.length >= 2 && parts[parts.length - 2] === "browse") {
      const j = jiraKey(parts[parts.length - 1]!);
      return j && { tracker: "jira", host, scope: j.scope, key: j.key, port: webPort, label: j.key, site: [authority, ...parts.slice(0, -2)].join("/") };
    }
    const dash = parts.indexOf("-");
    if (dash >= 2 && parts[dash + 1] === "issues" && parts[dash + 2] && parts.slice(0, dash).every(isPathSeg)) {
      const n = positiveInt(parts[dash + 2]!);
      if (n) return { tracker: "gitlab", host, scope: parts.slice(0, dash).join("/"), key: n, port: webPort, label: `${parts[dash - 1]}#${n}` };
    }
    return null;
  }
  if (!s.includes("://") && !s.includes("#") && s.includes("/")) {
    const i = s.indexOf("/");
    const host = s.slice(0, i);
    const key = s.slice(i + 1);
    if (!key.includes("/") && isTrackerHost(host) && host.toLowerCase() !== "github.com") {
      const j = jiraKey(key);
      if (j) return { tracker: "jira", host: host.toLowerCase(), scope: j.scope, key: j.key, port: 443, label: j.key, site: host.toLowerCase() };
    }
    return null;
  }
  if (!s.includes("/") && !s.includes("#") && !s.includes("://")) {
    const j = jiraKey(s);
    if (j) return { tracker: "jira", host: null, scope: j.scope, key: j.key, port: null, label: j.key };
  }
  return null;
}

export function refIdentity(raw: string): string {
  const p = parseIssueRef(raw.trim());
  if (!p) return raw.trim().toLowerCase();
  if (p.tracker === "github") return `github:${p.scope.toLowerCase()}#${p.key}`;
  return `${p.tracker}:${p.site ?? p.host ?? ""}:${p.port ?? ""}:${p.scope.toLowerCase()}:${p.key.toLowerCase()}`;
}

export function launchRef(raw: string): string {
  const p = parseIssueRef(raw);
  if (p?.tracker !== "jira" || /^https?:\/\//i.test(raw.trim())) return raw;
  return p.host ? `${p.host}/${p.key}` : p.key;
}

export function launchEntries(text: string): string[] {
  const out: string[] = [];
  for (const raw of String(text || "").split(/\r?\n/)) {
    const line = raw.trim().replace(/\s+/g, " ");
    if (!line) continue;
    const tokens = line.split(/[\s,]+/).filter(Boolean);
    if (tokens.length > 1 && tokens.every((t) => parseIssueRef(t))) out.push(...tokens);
    else out.push(line.replace(/,+$/, ""));
  }
  return out;
}

export function launchShorthand(line: string): string | null {
  const s = String(line || "").trim();
  const i = s.lastIndexOf("#");
  let head: string | undefined;
  let num: string | undefined;
  let hashed: boolean;
  if (i >= 0) {
    head = s.slice(0, i);
    num = s.slice(i + 1);
    hashed = true;
  } else {
    const m = s.match(/^([\s\S]*)\s(\S+)$/);
    head = m?.[1];
    num = m?.[2];
    hashed = false;
  }
  if (typeof head !== "string" || !/^[1-9]\d*$/.test(num ?? "")) return null;
  const words = head.split(/\s+/).filter(Boolean);
  const spaced = !hashed || /\s$/.test(head);
  if (spaced && words.length && words[words.length - 1]!.toLowerCase() === "issue") words.pop();
  else if (!hashed) return null;
  const name = words.join(" ").replace(/[/:]+$/, "");
  return !name || name.includes("://") || name.includes("#") ? null : name;
}

function mapValueCI(map: Record<string, string> | null | undefined, key: string | null | undefined): string | null {
  if (!map || !key) return null;
  const kl = key.toLowerCase();
  for (const [k, v] of Object.entries(map)) if (k.toLowerCase() === kl) return v;
  return null;
}

function pickProject(projects: readonly T3Project[], wanted: string | null): T3Project | null {
  const w = (wanted ?? "").trim();
  if (!w) return null;
  const byId = projects.find((p) => p.id === w);
  if (byId) return byId;
  const wl = w.toLowerCase();
  const byTitle = projects.filter((p) => !!p.title && p.title.toLowerCase() === wl);
  return byTitle.length === 1 ? byTitle[0]! : null;
}

export function shorthandProject(raw: string, d: ModelsView | null, aliases: readonly RepoOverride[] | null = d?.repoOverrides ?? null): T3Project | null {
  const name = launchShorthand(raw);
  if (!name || !d) return null;
  const projects = d.projects ?? [];
  const nl = name.toLowerCase();
  const same = (s: unknown) => typeof s === "string" && s.trim().toLowerCase() === nl;
  const sameRepo = (r: unknown) => typeof r === "string" && (same(r) || same(r.split("/").pop()));
  const hits = new Map<string, T3Project>();
  for (const p of projects) if (same(p.id) || same(p.title) || sameRepo(p.remote?.path ?? p.githubRepo)) hits.set(p.id, p);
  for (const o of aliases ?? []) {
    if (o.projectId && sameRepo(o.repo) && !hits.has(o.projectId)) hits.set(o.projectId, projects.find((p) => p.id === o.projectId) ?? { id: o.projectId });
  }
  const jiraTarget = mapValueCI(d.trackers?.jira, name)?.trim();
  if (jiraTarget) {
    const byId = projects.find((p) => p.id === jiraTarget);
    if (byId) hits.set(byId.id, byId);
    else {
      const wl = jiraTarget.toLowerCase();
      for (const p of projects) if (p.title && p.title.toLowerCase() === wl) hits.set(p.id, p);
    }
  }
  return hits.size === 1 ? [...hits.values()][0]! : null;
}

export function resolveIssueProject(issue: IssueRef, d: ModelsView | null): T3Project | null {
  if (!d) return null;
  const projects = d.projects ?? [];
  if ((issue.tracker === "github" || issue.tracker === "gitlab") && issue.host) {
    const hl = issue.host.toLowerCase();
    const sl = issue.scope.toLowerCase();
    for (const p of projects) {
      const r = p.remote;
      if (!r?.host || !r.path) continue;
      const portOk = issue.port != null && r.port != null ? issue.port === r.port : true;
      if (portOk && r.host.toLowerCase() === hl && r.path.toLowerCase() === sl) return p;
    }
  }
  if (issue.tracker === "github" && issue.host === "github.com" && (issue.port == null || issue.port === 443)) {
    return projects.find((p) => p.githubRepo?.toLowerCase() === issue.scope.toLowerCase()) ?? null;
  }
  const trackers = d.trackers ?? {};
  let mapped: string | null = null;
  if (issue.tracker === "jira") {
    const own = mapValueCI(trackers.jiraSites, issue.scope);
    const keyed = issue.host && own && own !== issue.site ? null : mapValueCI(trackers.jira, issue.scope);
    mapped = keyed ?? (issue.host ? mapValueCI(trackers.hosts, issue.host) : null);
  }
  else if (issue.tracker === "gitlab" && issue.host) mapped = mapValueCI(trackers.hosts, issue.host);
  return mapped ? pickProject(projects, mapped) : null;
}

export interface Unresolved {
  raw: string;
  parsed: IssueRef;
}

export function unresolvedRefs(refs: readonly string[], picks: ReadonlyMap<string, string>, d: ModelsView | null): Unresolved[] {
  const seen = new Set<string>();
  const out: Unresolved[] = [];
  for (const raw of refs) {
    if (seen.has(raw)) continue;
    seen.add(raw);
    const parsed = parseIssueRef(raw);
    if (!parsed || parsed.tracker === "github") continue;
    if (picks.has(raw) || !d || !resolveIssueProject(parsed, d)) out.push({ raw, parsed });
  }
  return out;
}

export interface ProjectOption {
  value: string;
  label: string;
}

export function projectOptions(projects: readonly T3Project[]): ProjectOption[] {
  const name = (p: T3Project) => p.title || p.id;
  const sorted = [...projects].sort((a, b) => {
    const ta = name(a).toLowerCase();
    const tb = name(b).toLowerCase();
    return ta < tb ? -1 : ta > tb ? 1 : a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
  const titles = new Map<string, number>();
  for (const p of sorted) titles.set(name(p).toLowerCase(), (titles.get(name(p).toLowerCase()) ?? 0) + 1);
  const prelim = sorted.map((p) => {
    const title = name(p);
    const dup = (titles.get(title.toLowerCase()) ?? 0) > 1;
    return { value: p.id, label: dup ? `${title} (${p.remote?.path || p.id})` : title, id: p.id, title };
  });
  const labels = new Map<string, number>();
  for (const o of prelim) labels.set(o.label.toLowerCase(), (labels.get(o.label.toLowerCase()) ?? 0) + 1);
  return [
    { value: "", label: "Choose a project..." },
    ...prelim.map((o) => ({ value: o.value, label: (labels.get(o.label.toLowerCase()) ?? 0) > 1 ? `${o.title} (${o.id})` : o.label })),
  ];
}

export function sourceLabel(src: string | null | undefined): string {
  if (src === "user") return "user config";
  if (src === "board") return "board setting";
  if (src === "default") return "default";
  if (src === "launch") return "this launch only";
  return String(src || "");
}

export function instanceName(id: string | null | undefined, d: ModelsView | null, ready: boolean): string {
  if (!ready) return id ? "..." : "";
  const name = id ? d?.instanceLabels?.[id] : null;
  return typeof name === "string" && name ? name : id || "";
}

export function formatModelChoice(m: ModelChoice | null | undefined, d: ModelsView | null, ready = true): string {
  if (!m) return "unset";
  if (m.mode === "default") return "provider default";
  if (m.mode === "pool") {
    const base = `pool ${m.pool || "?"}`;
    if (m.mixed) return `${base} (mixed)`;
    const detail = [m.model, m.effort].filter(Boolean).join(" · ");
    return detail ? `${base} (${detail})` : base;
  }
  return [instanceName(m.instanceId || m.provider, d, ready), m.model, m.effort].filter(Boolean).join(" · ") || "unset";
}

function reservePct(n: number): string {
  return n > 0 && n < 0.005 ? "<0.01%" : `${Math.round(n * 100) / 100}%`;
}

export function reserveNote(m: ModelChoice | null | undefined): string {
  if (!m || m.mode === "pool" || m.status !== "reserve" || typeof m.usageLeft !== "number" || !(typeof m.reserve === "number" && m.reserve > 0)) return "";
  return `${reservePct(m.usageLeft)} left, ${reservePct(m.reserve)} reserve`;
}

export type ModelPart = { t: "text" | "val" | "ovr" | "err"; s: string } | { t: "warn"; s: string };

function warn(m: ModelChoice | null | undefined, who?: string): ModelPart[] {
  const note = reserveNote(m);
  return note ? [{ t: "text", s: " · " }, { t: "warn", s: `${who ? `${who} at reserve: ` : "At reserve: "}${note}` }] : [];
}

export interface ModelState {
  data: ModelsView | null;
  error: string | null;
}

export function projectOverrides(d: ModelsView, role: LaunchOverrideRole): RepoOverride[] {
  const entries = (role === "ticket" ? d.repoOverrides : d.workerRepoOverrides) ?? [];
  if (!d.launchOverrides) return entries;
  const byProject = new Map(entries.map((o) => [o.projectId, o]));
  const out: RepoOverride[] = [];
  for (const target of d.launchOverrides.targets) {
    if (target.kind !== "project" || target.missing) continue;
    const { effective, saved, checkedIn } = target[role];
    const entry = byProject.get(target.key);
    if (!saved && !checkedIn && effective.source !== "user repo override" && !entry) continue;
    out.push({ ...entry, ...effective, projectId: target.key, title: target.label, repo: null });
  }
  return out;
}

export interface OverrideMatch {
  matched: RepoOverride[];
  uses: number[];
  rest: string[];
  pending: string[];
}

export function matchOverrides(refs: readonly string[], picks: ReadonlyMap<string, string>, d: ModelsView, ovrs: readonly RepoOverride[]): OverrideMatch {
  const matched: RepoOverride[] = [];
  const seen: Set<string>[] = [];
  const rest: string[] = [];
  const pending: string[] = [];
  const wait = (raw: string) => {
    if (!pending.includes(raw)) pending.push(raw);
  };
  const take = (raw: string, o: RepoOverride | null) => {
    if (!o) {
      if (!rest.includes(raw)) rest.push(raw);
    } else {
      if (!matched.includes(o)) {
        matched.push(o);
        seen.push(new Set());
      }
      seen[matched.indexOf(o)]!.add(raw);
    }
  };
  for (const raw of refs) {
    const parsed = parseIssueRef(raw);
    if (!parsed) {
      const p = shorthandProject(raw, d, ovrs);
      if (p) take(raw, ovrs.find((x) => x.projectId === p.id) ?? null);
      else wait(raw);
      continue;
    }
    const picked = picks.get(raw);
    if (picked) {
      take(raw, ovrs.find((x) => x.projectId === picked) ?? null);
      continue;
    }
    const resolved = resolveIssueProject(parsed, d);
    if (resolved) take(raw, ovrs.find((x) => x.projectId === resolved.id) ?? null);
    else if (parsed.tracker === "github") take(raw, null);
    else wait(raw);
  }
  return { matched, uses: seen.map((x) => x.size), rest, pending };
}

export function askModelLine(st: ModelState): ModelPart[] {
  const d = st.data;
  if (!d) return st.error ? [{ t: "err", s: st.error }] : [{ t: "text", s: "Ask model: loading..." }];
  const a = d.ask ?? {};
  const out: ModelPart[] = a.error
    ? [{ t: "err", s: `Ask model error (${sourceLabel(a.source)}): ${a.error}` }]
    : d.ask
      ? [{ t: "text", s: "Ask: " }, { t: "val", s: formatModelChoice(a, d) }, { t: "text", s: ` (${sourceLabel(a.source)})` }, ...warn(a)]
      : [{ t: "text", s: "No Ask model set" }];
  if (st.error) out.push({ t: "err", s: ` · ${st.error}` });
  return out;
}
