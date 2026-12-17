import type { ModelChoice, RepoOverride } from "../api/board";
import { asModelsData, poolInfo, type ModelsData } from "../settings/models";
import { formatModelChoice, instanceName, matchOverrides, projectOverrides, reserveNote, sourceLabel, type ModelState } from "./refs";

export type LaunchRole = "ticket" | "worker";

export type BadgeStatus = "error" | "reserve" | null;

export interface Badge {
  role: LaunchRole;
  name: string;
  summary: string;
  tip: string[];
  override: boolean;
  status: BadgeStatus;
}

const ROLES: Record<LaunchRole, { name: string; title: string }> = {
  ticket: { name: "Ticket", title: "Ticket launches" },
  worker: { name: "Worker", title: "Worker launches" },
};

const LISTED_OVERRIDES = 5;
const LISTED_GROUPS = 6;

export function shortModel(model: string): string {
  const base = model.slice(model.lastIndexOf("/") + 1);
  return base.replace(/^claude-/i, "") || base;
}

export function badgeSummary(m: ModelChoice, d: ModelsData | null): string {
  if (m.error) return "error";
  if (m.mode === "default") return "provider default";
  if (m.mode === "pool") return `pool ${m.pool || "?"}`;
  const head = m.model ? shortModel(m.model) : instanceName(m.instanceId || m.provider, d, true);
  return [head, m.effort].filter(Boolean).join(" · ") || "unset";
}

function modeLine(m: ModelChoice): string {
  if (m.mode === "default") return "Mode: provider default";
  if (m.mode === "pool") return `Mode: pool ${m.pool || "?"}`;
  return "Mode: specific model";
}

function detail(m: ModelChoice, d: ModelsData | null): string | null {
  if (m.mode === "default") return null;
  if (m.mode === "pool") {
    const known = !!m.pool && (d?.pools ?? []).some((p) => p.name === m.pool);
    return known ? poolInfo(d, m.pool!) : formatModelChoice(m, d);
  }
  return formatModelChoice(m, d);
}

function sourceLine(m: ModelChoice): string {
  return `Source: ${sourceLabel(m.source) || "unknown"}`;
}

export function choiceLines(m: ModelChoice, d: ModelsData | null): string[] {
  if (m.error) return [`Error: ${m.error}`, sourceLine(m)];
  const reserve = reserveNote(m);
  return [modeLine(m), detail(m, d), sourceLine(m), reserve ? `At reserve: ${reserve}` : null].filter((x): x is string => !!x);
}

function oneLine(m: ModelChoice, d: ModelsData | null): string {
  if (m.error) return `error - ${m.error}`;
  if (m.mode === "pool") return [`pool ${m.pool || "?"}`, detail(m, d)].filter(Boolean).join(" · ");
  return detail(m, d) ?? "provider default";
}

function choiceKey(m: ModelChoice): string {
  if (m.error) return JSON.stringify(["error", m.error]);
  if (m.mode === "pool") return JSON.stringify(["pool", m.pool ?? null]);
  if (m.mode === "default") return JSON.stringify(["default"]);
  return JSON.stringify(["model", m.instanceId || m.provider || null, m.model ?? null, m.effort ?? null]);
}

const scope = (o: RepoOverride) => o.source === "user project override" ? "Project" : "Repo";
const label = (o: RepoOverride) => (o.repo ? `${o.title} (${o.repo})` : o.title);

function statusOf(choices: readonly ModelChoice[]): BadgeStatus {
  if (choices.some((m) => !!m.error)) return "error";
  return choices.some((m) => !!reserveNote(m)) ? "reserve" : null;
}

interface Group {
  who: string;
  m: ModelChoice;
  repos: number;
}

export function launchBadge(role: LaunchRole, refs: readonly string[], picks: ReadonlyMap<string, string>, st: ModelState): Badge {
  const r = ROLES[role];
  const head = { role, name: r.name };
  const d = asModelsData(st.data);
  if (!d) {
    return st.error
      ? { ...head, summary: "unavailable", tip: [r.title, st.error], override: false, status: "error" }
      : { ...head, summary: "loading...", tip: [r.title, "Loading models..."], override: false, status: null };
  }
  const ovrs = projectOverrides(d, role);
  if (!d[role] && !ovrs.length && !st.error) return { ...head, summary: "unset", tip: [r.title, "Not set"], override: false, status: null };
  const base = d[role] ?? {};
  const { matched, uses, rest, pending } = matchOverrides(refs, picks, d, ovrs);
  const groups: Group[] = [...matched.map((o, i) => ({ who: label(o), m: o as ModelChoice, repos: uses[i] ?? 1 })), ...(rest.length && matched.length ? [{ who: rest.join(", "), m: base, repos: rest.length }] : [])].sort(
    (a, b) => Number(!!b.m.error) - Number(!!a.m.error),
  );
  let badge: Badge;
  if (matched.length === 1 && !rest.length) {
    const o = matched[0]!;
    badge = {
      ...head,
      summary: badgeSummary(o, d),
      tip: [r.title, `${scope(o)} override: ${label(o)} overrides ${sourceLabel(base.source) || "the default"}`, ...choiceLines(o, d)],
      override: true,
      status: statusOf([o]),
    };
  } else if (groups.length) {
    const bad = groups.every((g) => !!g.m.error);
    const same = !bad && new Set(groups.map((g) => choiceKey(g.m))).size === 1 && !groups[0]!.m.error;
    const shown = groups.slice(0, LISTED_GROUPS);
    const hidden = groups.slice(LISTED_GROUPS).reduce((n, g) => n + g.repos, 0);
    const more = hidden ? [`${hidden} more ${hidden === 1 ? "issue" : "issues"}`] : [];
    const reserves = shown.filter((g) => !g.m.error && reserveNote(g.m)).map((g) => `${g.who} at reserve: ${reserveNote(g.m)}`);
    const tip = same
      ? [r.title, modeLine(groups[0]!.m), detail(groups[0]!.m, d), ...shown.map((g) => `${g.who}: ${sourceLabel(g.m.source)}`), ...more, ...reserves]
      : [r.title, bad ? null : "Mixed: these issues launch with different models", ...shown.map((g) => `${g.who}: ${oneLine(g.m, d)} · ${sourceLabel(g.m.source)}`), ...more, ...reserves];
    badge = {
      ...head,
      summary: bad ? "error" : same ? badgeSummary(groups[0]!.m, d) : "mixed",
      tip: tip.filter((x): x is string => !!x),
      override: true,
      status: statusOf(groups.map((g) => g.m)),
    };
  } else if (pending.length && !rest.length) {
    badge = {
      ...head,
      summary: "needs project",
      tip: [r.title, `Without a repo override: ${oneLine(base, d)} · ${sourceLabel(base.source)}`, ...(!base.error && reserveNote(base) ? [`At reserve: ${reserveNote(base)}`] : [])],
      override: false,
      status: statusOf([base]),
    };
  } else {
    const rows = ovrs.map((o) => `${scope(o)} override for ${label(o)}: ${sourceLabel(o.source)} ${o.error ? `- ${o.error}` : `sets ${formatModelChoice(o, d)}`}`);
    const more = rows.length > LISTED_OVERRIDES ? [`${rows.length - LISTED_OVERRIDES} more ${d.launchOverrides ? "" : "repo "}overrides in Settings`] : [];
    badge = { ...head, summary: badgeSummary(base, d), tip: [r.title, ...choiceLines(base, d), ...rows.slice(0, LISTED_OVERRIDES), ...more], override: false, status: statusOf([base]) };
  }
  if (pending.length) badge.tip.push(`${pending.join(", ")}: needs a project before its model is known`);
  if (refs.length && d.projectsError) {
    badge.tip.push(`Repo overrides unknown: could not load T3 projects: ${d.projectsError}`);
    badge.status = "error";
  }
  if (st.error) {
    badge.tip.push(st.error);
    badge.status = "error";
  }
  return badge;
}

export function launchBadges(refs: readonly string[], picks: ReadonlyMap<string, string>, st: ModelState): Badge[] {
  return [launchBadge("ticket", refs, picks, st), launchBadge("worker", refs, picks, st)];
}
