import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { hm } from "./time";

export type MemberStatus = "ready" | "reserve" | "unread" | "limited" | "disabled" | "unknown";

export interface RouteMember {
  instanceId: string;
  name: string;
  status: MemberStatus | string;
  share: number | null;
  reason: string;
  running: number | null;
  limitedUntil: string | null;
  limitedUntilLocal: string | null;
  limitReason: string | null;
  model: string | null;
  effort: string | null;
  reserve: number | null;
  usageLeft: number | null;
}

export interface Routing {
  mode: string;
  pool: string | null;
  strategy: string | null;
  shareBasis: string;
  picks: number;
  window: string;
  error: string | null;
  runningError: string | null;
  members: RouteMember[];
}

type Obj = { [key: string]: JsonValue | undefined };

function obj(v: JsonValue | undefined): Obj | null {
  return v !== null && typeof v === "object" && !Array.isArray(v) ? v : null;
}

const str = (v: JsonValue | undefined): string | null => (typeof v === "string" && v ? v : null);
const num = (v: JsonValue | undefined): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

export type InstanceLabels = Readonly<Record<string, string>> | null | undefined;

export function instanceName(id: string, labels: InstanceLabels): string {
  const name = labels?.[id];
  return typeof name === "string" && name ? name : id;
}

function memberOf(v: JsonValue, labels: InstanceLabels): RouteMember | null {
  const m = obj(v);
  const instanceId = str(m?.instanceId);
  if (!m || !instanceId) return null;
  return {
    instanceId,
    name: instanceName(instanceId, labels),
    status: str(m.status) ?? "unknown",
    share: num(m.share),
    reason: str(m.reason) ?? "",
    running: num(m.running),
    limitedUntil: str(m.limitedUntil),
    limitedUntilLocal: str(m.limitedUntilLocal),
    limitReason: str(m.limitReason),
    model: str(m.model),
    effort: str(m.effort),
    reserve: num(m.reserve),
    usageLeft: num(m.usageLeft),
  };
}

export function routingOf(v: JsonValue | undefined, labels?: InstanceLabels): Routing | null {
  const r = obj(v);
  if (!r) return null;
  const mode = str(r.mode) ?? "pool";
  const members = (Array.isArray(r.members) ? r.members : []).flatMap((m) => memberOf(m, labels) ?? []);
  if (mode === "pool") members.sort((a, b) => (b.share ?? 0) - (a.share ?? 0));
  return {
    mode,
    pool: str(r.pool),
    strategy: str(r.strategy),
    shareBasis: str(r.shareBasis) ?? "picks",
    picks: num(r.picks) ?? 0,
    window: str(r.window) ?? "24h",
    error: str(r.error),
    runningError: str(r.runningError),
    members,
  };
}

export const STATUS_WORD: Readonly<Record<string, string>> = {
  ready: "ready",
  reserve: "at reserve",
  unread: "usage unknown, held",
  limited: "limited",
  disabled: "disabled",
  unknown: "unknown",
};

export const statusWord = (s: string) => STATUS_WORD[s] ?? s;

export function routePct(m: RouteMember): string {
  return m.share === null ? "" : `${Math.round(m.share * 100)}%`;
}

export function routeReset(m: RouteMember): string {
  return m.status === "limited" && (m.limitedUntil || m.limitedUntilLocal) ? `until ${hm(m.limitedUntil, m.limitedUntilLocal)}` : "";
}

const reservePct = (n: number) => (n > 0 && n < 0.005 ? "<0.01%" : `${Math.round(n * 100) / 100}%`);

export function reserveNote(m: RouteMember): string {
  if (m.status !== "reserve" || m.usageLeft === null || m.reserve === null || m.reserve <= 0) return "";
  return `${reservePct(m.usageLeft)} left, ${reservePct(m.reserve)} reserve`;
}

export function routeName(r: Routing, m: RouteMember, short = false): string {
  if (r.mode !== "pool") return `${[m.name, ...(short ? [] : [m.model, m.effort])].filter(Boolean).join(" · ")} (no pool)`;
  return [m.name, routePct(m), routeReset(m)].filter(Boolean).join(" ");
}

export function statusTip(m: Pick<RouteMember, "status" | "reserve">): string | undefined {
  if (m.status !== "unread") return undefined;
  const held = m.reserve !== null && m.reserve > 0 ? `its ${reservePct(m.reserve)} reserve` : "its reserve";
  return `Usage unknown: no usage reading for this member, so ${held} keeps it for last-resort picks`;
}

function routeLabel(r: Routing, m: RouteMember, short = false): string {
  const note = reserveNote(m);
  return `${routeName(r, m, short)}${note ? ` · ${note}` : ""}`;
}

export function routeSummary(r: Routing): string {
  if (!r.members.length) return `Launch routing unknown${r.error ? `: ${r.error}` : ""}`;
  return `Launch routing: ${r.members.map((m) => `${routeLabel(r, m)}, ${statusWord(m.status)}`).join("; ")}`;
}

export function routeHead(r: Routing): string {
  if (r.mode === "pool") {
    const basis =
      r.shareBasis === "picks"
        ? `share of the ${r.picks} ${r.picks === 1 ? "pick" : "picks"} in the last ${r.window}`
        : `no picks in the last ${r.window}, so share is the configured weight`;
    return `Pool ${r.pool ?? "unnamed"}, strategy ${r.strategy ?? "unknown"}; ${basis}.`;
  }
  const m = r.members[0];
  if (!m) return "No pool.";
  return `No pool: launches run on ${m.name}${m.model ? `, ${m.model}` : ""}${m.effort ? `, effort ${m.effort}` : ""}.`;
}

export function memberFacts(r: Routing, m: RouteMember): { line: string; why: string } {
  const bits = [m.name, statusWord(m.status)];
  if (r.mode === "pool") bits.push(routePct(m));
  if (m.running !== null) bits.push(`${m.running} running`);
  const why: string[] = [];
  if (m.reason) why.push(/^limited until /.test(m.reason) && Date.parse(m.limitedUntil ?? "") ? `limited until ${hm(m.limitedUntil, m.limitedUntilLocal)}` : m.reason);
  if (m.status === "limited" && (m.limitedUntil || m.limitedUntilLocal)) {
    why.push(`Limit resets ${hm(m.limitedUntil, m.limitedUntilLocal)}${m.limitReason ? ` (${m.limitReason})` : ""}`);
  }
  return { line: bits.filter(Boolean).join(" · "), why: why.join(". ") };
}

export function routeHealth(r: Routing): string {
  const where = r.mode === "pool" ? `Pool ${r.pool ?? "unnamed"}` : "No pool";
  if (!r.members.length) return `${where}: routing unknown${r.error ? `, ${r.error}` : ""}`;
  const counts = new Map<string, number>();
  for (const m of r.members) counts.set(statusWord(m.status), (counts.get(statusWord(m.status)) ?? 0) + 1);
  return `${where}: ${[...counts].map(([word, n]) => `${n} ${word}`).join(", ")}`;
}
