import type { UsageWindow } from "../api/board";
import type { UsageStats } from "../api/generated/UsageStats";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { instanceName, statusWord, type InstanceLabels } from "../shell/routing";
import { hm, stamp, ymdhm } from "../shell/time";
import { num, obj, str } from "./queue";

export const USAGE_WINDOWS: readonly UsageWindow[] = ["1h", "24h", "7d", "all"];
export const USAGE_WINDOW_KEY = "t3board.routing.window";

export const RP_PICK: Readonly<Record<string, string>> = {
  weighted: "weight",
  priority: "priority",
  cheapest: "cheapest",
  headroom: "headroom",
  "last-resort": "last resort",
  moved: "moved",
};

export const RP_SKIP: Readonly<Record<string, string>> = {
  limited: "limited",
  reserve: "at reserve",
  unread: "usage unknown",
  disabled: "disabled",
  constrained: "constrained",
  "missing-model": "missing model",
  "missing-effort": "missing effort",
  other: "other",
};

export const SERIES_COLORS = 5;

export function windowWord(w: string): string {
  return w === "all" ? "All" : w;
}

type Counts = Readonly<Record<string, number>>;

function countsOf(v: JsonValue | undefined): Counts {
  const o = obj(v);
  if (!o) return {};
  const out: Record<string, number> = {};
  for (const [k, n] of Object.entries(o)) {
    const x = num(n);
    if (x !== null) out[k] = x;
  }
  return out;
}

export function countLine(o: Counts, names: Readonly<Record<string, string>>): string {
  return Object.entries(o)
    .filter(([, n]) => n > 0)
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([k, n]) => `${names[k] ?? k} ${n}`)
    .join(" · ");
}

export function spanWord(window: string, what = "picks"): string {
  return window === "all" ? `in all kept ${what}` : `in the last ${window}`;
}

export function tok(n: number): string {
  if (n < 1000) return String(n);
  for (const [div, unit] of [
    [1e3, "k"],
    [1e6, "M"],
    [1e9, "B"],
  ] as const) {
    const v = n / div;
    const shown = v < 100 ? Math.round(v * 10) / 10 : Math.round(v);
    if (shown < 1000 || unit === "B") return `${shown}${unit}`;
  }
  return String(n);
}

export interface TokenPair {
  input: number;
  output: number;
  runs: number;
}

function pairOf(v: JsonValue | undefined): TokenPair {
  const o = obj(v);
  return { input: num(o?.input) ?? 0, output: num(o?.output) ?? 0, runs: num(o?.runs) ?? 0 };
}

export const tokPair = (t: TokenPair) => `${tok(t.input)} in · ${tok(t.output)} out`;
export const tokSum = (t: TokenPair) => t.input + t.output;

export function bucketWidth(mins: number): string {
  return mins >= 60 ? `${Math.round((mins / 60) * 10) / 10} h` : `${Math.round(mins)} min`;
}

export interface UsageMember {
  instanceId: string;
  name: string;
  status: string;
  share: number | null;
  picks: number;
  running: number | null;
  reserve: number | null;
  usageLeft: number | null;
  usageResets: string | null;
  limitedUntil: string | null;
  limitReason: string | null;
  model: string | null;
  effort: string | null;
  facts: string;
  why: string;
}

export interface Bar {
  title: string;
  segs: { id: string; color: number; pct: number }[];
}

export interface Chart {
  bars: Bar[];
  label: string;
  from: string;
  key: { id: string; name: string; color: number; extra: string }[];
}

export interface UsageView {
  pool: boolean;
  totals: string;
  members: UsageMember[];
  error: string | null;
  picks: Chart | null;
  tokensLine: string;
  providers: string | null;
  tokens: Chart | null;
  why: string | null;
  recent: { at: string; title: string | null; text: string }[];
}

export interface Running {
  instanceId: string;
  threads: number;
}

export function runningOf(v: JsonValue | undefined): Running[] | null {
  if (!Array.isArray(v)) return null;
  return v.flatMap((x) => {
    const o = obj(x);
    const id = str(o?.instanceId);
    return o && id ? [{ instanceId: id, threads: num(o.threads) ?? 0 }] : [];
  });
}

export function runningLine(running: Running[] | null, error: string | null, labels: InstanceLabels): string {
  if (error) return `Running threads unknown: ${error}`;
  if (!running) return "Running threads unknown.";
  const busy = running.filter((x) => x.threads > 0);
  return busy.length ? busy.map((x) => `${instanceName(x.instanceId, labels)} ${x.threads}`).join(" · ") : "No threads running.";
}

function color(ids: readonly string[], id: string): number {
  const i = ids.indexOf(id);
  return i < 0 ? SERIES_COLORS - 1 : Math.min(SERIES_COLORS - 1, i);
}

function bars(buckets: readonly JsonValue[], ids: readonly string[], colors: readonly string[], value: (b: JsonValue, id: string) => number, title: (n: number) => string): { bars: Bar[]; most: number } {
  const sums = buckets.map((b) => ids.reduce((a, id) => a + value(b, id), 0));
  const peak = Math.max(1, ...sums);
  return {
    most: Math.max(0, ...sums),
    bars: buckets.map((b, i) => ({
      title: title(sums[i] ?? 0),
      segs: ids.flatMap((id) => {
        const n = value(b, id);
        return n ? [{ id, color: color(colors, id), pct: (n / peak) * 100 }] : [];
      }),
    })),
  };
}

function memberOf(v: JsonValue, pool: boolean, live: Running[] | null | undefined, labels: InstanceLabels): UsageMember | null {
  const m = obj(v);
  const instanceId = str(m?.instanceId);
  if (!m || !instanceId) return null;
  const status = str(m.status) ?? "unknown";
  const share = num(m.share);
  const picks = num(m.picks) ?? 0;
  const run = live === undefined ? num(m.running) : live ? (live.find((x) => x.instanceId === instanceId)?.threads ?? 0) : null;
  const usageLeft = num(m.usageLeft);
  const resetsIso = str(m.usageResetsAt);
  const resetsLocal = str(m.usageResetsAtLocal);
  const usageResets = resetsIso || resetsLocal ? ymdhm(resetsIso, resetsLocal) : null;
  const until = str(m.limitedUntil);
  const untilLocal = str(m.limitedUntilLocal);
  const model = str(m.model);
  const effort = str(m.effort);
  const facts = [statusWord(status)];
  if (pool) facts.push(`${picks} ${picks === 1 ? "pick" : "picks"}`);
  if (run !== null) facts.push(`${run} running`);
  if (usageLeft !== null) facts.push(`${Math.round(usageLeft)}% usage left${usageResets ? `, resets ${usageResets}` : ""}`);
  if (!pool) facts.push(...[model, effort ? `effort ${effort}` : null].filter((x): x is string => !!x));
  const reason = str(m.reason);
  const picked = countLine(countsOf(m.reasons), RP_PICK);
  const skipped = countLine(countsOf(m.skips), RP_SKIP);
  const why = [status !== "ready" && reason && !/^limited until/.test(reason) ? reason : null, picked ? `picked by ${picked}` : null, skipped ? `skipped: ${skipped}` : null]
    .filter(Boolean)
    .join(". ");
  return {
    instanceId,
    name: instanceName(instanceId, labels),
    status,
    share,
    picks,
    running: run,
    reserve: num(m.reserve),
    usageLeft,
    usageResets,
    limitedUntil: until || untilLocal ? hm(until, untilLocal) : null,
    limitReason: str(m.limitReason),
    model,
    effort,
    facts: facts.join(" · "),
    why,
  };
}

export function usageView(d: UsageStats, liveRunning: Running[] | null | undefined, labels: InstanceLabels): UsageView {
  const pool = d.mode === "pool";
  const running = liveRunning !== undefined ? liveRunning : runningOf(d.running as JsonValue | undefined);
  const raw = d.members.flatMap((m) => memberOf(m, pool, liveRunning, labels) ?? []);
  const members = pool ? [...raw].sort((a, b) => (b.share ?? 0) - (a.share ?? 0)) : raw;
  const totals: string[] = [];
  if (pool) {
    totals.push(`${d.picks} ${d.picks === 1 ? "pick" : "picks"} ${spanWord(d.window)}`);
    if (d.shareBasis === "weight") totals.push("share is the configured weight");
    const gone = d.former.reduce<number>((a, f) => a + (num(obj(f)?.picks) ?? 0), 0);
    if (gone) totals.push(`${gone} by former members`);
  } else totals.push("no pool: every launch runs on one instance");
  if (running) totals.push(`${running.reduce((a, x) => a + x.threads, 0)} running`);
  const ids = [...d.members, ...d.former].flatMap((m) => str(obj(m)?.instanceId) ?? []);
  const since = d.since || d.sinceLocal ? hm(d.since, d.sinceLocal) : null;

  let picks: Chart | null = null;
  const series = obj(d.series);
  const pickBuckets = Array.isArray(series?.buckets) ? series.buckets : [];
  if (pool && pickBuckets.length && d.picks) {
    const b = bars(pickBuckets, ids, ids, (x, id) => num(obj(obj(x)?.counts)?.[id]) ?? 0, (n) => `${n} ${n === 1 ? "pick" : "picks"}`);
    picks = {
      bars: b.bars,
      label: `${d.picks} ${d.picks === 1 ? "pick" : "picks"} ${spanWord(d.window)} in ${pickBuckets.length} bars of ${bucketWidth(num(series?.bucketMinutes) ?? 0)}, at most ${b.most} in one bar`,
      from: since ?? "first pick",
      key: ids.map((id) => ({ id, name: instanceName(id, labels), color: color(ids, id), extra: "" })),
    };
  }

  const t = obj(d.tokens);
  const span = spanWord(d.window, "runs");
  let tokensLine: string;
  let providers: string | null = null;
  let tokens: Chart | null = null;
  if (!t) tokensLine = "T3 reports no token counts yet.";
  else {
    const all = pairOf(d.tokens);
    if (!all.runs) tokensLine = `No token counts ${span}.`;
    else {
      tokensLine = `${tokPair(all)} · ${all.runs} ${all.runs === 1 ? "run" : "runs"} ${span}`;
      const provs = Object.entries(obj(t.byProvider) ?? {})
        .map(([k, p]) => [k, pairOf(p)] as const)
        .filter(([, p]) => p.runs > 0)
        .sort((a, b) => a[0].localeCompare(b[0]));
      if (provs.length) providers = `By provider: ${provs.map(([k, p]) => `${k} ${tokPair(p)}`).join("; ")}`;
      const by = Object.fromEntries(Object.entries(obj(t.byInstance) ?? {}).map(([k, p]) => [k, pairOf(p)]));
      const tidsKnown = ids.filter((id) => by[id] && tokSum(by[id]) > 0);
      const tids = [...tidsKnown, ...Object.keys(by).filter((id) => !ids.includes(id) && tokSum(by[id]!) > 0).sort()];
      const ts = obj(d.tokenSeries);
      const tb = Array.isArray(ts?.buckets) ? ts.buckets : [];
      if (tb.length && tids.length) {
        const value = (x: JsonValue, id: string) => (num(obj(obj(x)?.input)?.[id]) ?? 0) + (num(obj(obj(x)?.output)?.[id]) ?? 0);
        const b = bars(tb, tids, ids, value, (n) => `${tok(n)} tokens`);
        tokens = {
          bars: b.bars,
          label: `${tok(tokSum(all))} tokens ${span} in ${tb.length} bars of ${bucketWidth(num(ts?.bucketMinutes) ?? 0)}, at most ${tok(b.most)} in one bar`,
          from: since ?? "first run",
          key: tids.map((id) => ({ id, name: instanceName(id, labels), color: color(ids, id), extra: tok(tokSum(by[id]!)) })),
        };
      }
    }
  }

  const pickLine = countLine(countsOf(d.reasons), RP_PICK);
  const skipTotals: Record<string, number> = {};
  for (const m of d.members) for (const [k, n] of Object.entries(countsOf(obj(m)?.skips))) skipTotals[k] = (skipTotals[k] ?? 0) + n;
  const skipLine = countLine(skipTotals, RP_SKIP);
  const why = pool && (pickLine || skipLine) ? [pickLine ? `Picks: ${pickLine}.` : null, skipLine ? `Skips: ${skipLine}.` : null].filter(Boolean).join(" ") : null;
  const recent = d.recent.slice(0, 5).flatMap((p) => {
    const o = obj(p);
    if (!o) return [];
    const kind = str(o.kind) ?? "";
    return [{ at: hm(str(o.at), str(o.atLocal)), title: stamp(str(o.at)), text: `${instanceName(str(o.instanceId) ?? "", labels)} · ${RP_PICK[kind] ?? kind}` }];
  });
  return { pool, totals: totals.join(" · "), members, error: d.error, picks, tokensLine, providers, tokens, why, recent };
}

export function routeMeta(live: JsonValue | undefined): string {
  const r = obj(live);
  if (!r) return "";
  const strategy = str(r.strategy);
  return r.mode === "pool" ? `pool ${str(r.pool) ?? "unnamed"}${strategy ? ` · ${strategy}` : ""}` : "no pool";
}
