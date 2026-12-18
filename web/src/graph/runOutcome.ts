import { isMapPreview, type FlowRunPreview, type RunStartReply } from "../api/board";
import type { MapEntry } from "../api/generated/MapEntry";
import type { MapPreview } from "../api/generated/MapPreview";
import type { RunEntry } from "../api/generated/RunEntry";

export interface Outcome {
  id: string;
  members: number;
  lines: string[];
}

type Issue = { repo: string; number: number };
type JiraKey = { site: string; key: string };

const keyOf = (i: Issue) => `${i.repo}#${i.number}`.toLowerCase();
const nameOf = (i: Issue) => `${i.repo}#${i.number}`;
const mapKeyOf = (i: JiraKey) => `${i.site}/${i.key}`.toLowerCase();
const mapNameOf = (i: JiraKey) => i.key;
const trim = (s: string) => s.trim().replace(/\.+$/, "");
const isIssue = (x: unknown): x is Issue => !!x && typeof x === "object" && typeof (x as Issue).repo === "string" && typeof (x as Issue).number === "number";
const isJiraKey = (x: unknown): x is JiraKey => !!x && typeof x === "object" && typeof (x as JiraKey).site === "string" && typeof (x as JiraKey).key === "string";

interface Picked {
  label?: string;
  url?: string;
  run?: string;
  error?: string;
  reason?: string;
  launched?: { ok?: boolean; error?: string; retryable?: boolean; atCap?: boolean } | null;
}

function refOf(e: Picked): string {
  const m = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/(?:issues|pull)\/(\d+)/.exec(e.url ?? "");
  return m ? `${m[1]}#${m[2]}` : e.label || e.url || "An issue";
}

function pickLines(id: string, pick: unknown): string[] {
  if (!pick || typeof pick !== "object") return [];
  const p = pick as { error?: unknown; picked?: unknown };
  if (typeof p.error === "string") return [`The run's first launch pass failed: ${trim(p.error)}. The run launches its issues on later passes.`];
  const list = Array.isArray(p.picked) ? (p.picked as Picked[]) : [];
  return list.flatMap((e) => {
    if (e?.run !== id) return [];
    const who = refOf(e);
    const l = e.launched;
    if (e.error) return [`${who} could not launch: ${trim(e.error)}.`];
    if (e.reason) return [`${who} did not launch yet: ${trim(e.reason)}.`];
    if (l && typeof l === "object" && l.ok !== true) {
      const why = trim(l.error || "the launch failed");
      return [l.retryable || l.atCap ? `${who} did not launch yet: ${why}. The run tries again.` : `${who} could not launch: ${why}.`];
    }
    return [];
  });
}

function mapOutcomeOf(shown: MapPreview, r: RunStartReply | null | undefined): Outcome {
  const raw = r?.run?.jira ?? [];
  const out: Outcome = { id: r?.run?.id ?? "", members: raw.length, lines: [] };
  const got = r?.preview && isMapPreview(r.preview) ? r.preview : null;
  const was = [...shown.start, ...shown.wait];
  const wasKeys = new Set(was.map(mapKeyOf));
  const saved = got ? [...got.start, ...got.wait] : raw.every(isJiraKey) ? (raw as JiraKey[]) : null;
  const changed: string[] = [];
  if (saved) {
    const now = new Set(saved.map(mapKeyOf));
    const skipped = new Map<string, MapEntry>((got?.skipped ?? []).map((e) => [mapKeyOf(e), e]));
    for (const i of was) {
      if (now.has(mapKeyOf(i))) continue;
      const why = skipped.get(mapKeyOf(i))?.why;
      changed.push(`${mapNameOf(i)} left the run${why ? ` (${trim(why)})` : ""}`);
    }
    const joined = saved.filter((i) => !wasKeys.has(mapKeyOf(i))).map(mapNameOf);
    if (joined.length) changed.push(`${joined.join(", ")} joined it`);
  }
  if (got) {
    const now = new Set((saved ?? []).map(mapKeyOf));
    const startWas = new Set(shown.start.map(mapKeyOf));
    for (const e of got.wait) if (startWas.has(mapKeyOf(e)) && now.has(mapKeyOf(e))) changed.push(`${mapNameOf(e)} now waits instead of starting${e.why ? ` (${trim(e.why)})` : ""}`);
    for (const e of got.start) if (wasKeys.has(mapKeyOf(e)) && !startWas.has(mapKeyOf(e)) && now.has(mapKeyOf(e))) changed.push(`${mapNameOf(e)} now starts at once`);
    const waitWas = new Map(shown.wait.map((e) => [mapKeyOf(e), trim(e.why || "")] as const));
    for (const e of got.wait) {
      const before = waitWas.get(mapKeyOf(e));
      if (before !== undefined && now.has(mapKeyOf(e)) && trim(e.why || "") !== before) changed.push(`${mapNameOf(e)} now waits for another reason${e.why ? ` (${trim(e.why)})` : ""}`);
    }
  }
  if (changed.length) out.lines.push(`The flow changed after the preview: ${changed.join("; ")}.`);
  out.lines.push(...pickLines(out.id, r?.pick));
  return out;
}

export function outcomeOf(shown: FlowRunPreview, r: RunStartReply | null | undefined): Outcome {
  if (isMapPreview(shown)) return mapOutcomeOf(shown, r);
  const raw = r?.run?.members ?? [];
  const out: Outcome = { id: r?.run?.id ?? "", members: raw.length, lines: [] };
  const failed = new Map((r?.optIn ?? []).filter((o) => o.status !== "added").map((o) => [(o.issue ?? "").toLowerCase(), { name: o.issue || "An issue", why: trim(o.error || o.status || "not added") }] as const));
  const got = r?.preview && !isMapPreview(r.preview) ? r.preview : null;
  const was = [...shown.start, ...shown.wait];
  const wasKeys = new Set(was.map(keyOf));
  const saved = raw.every(isIssue) ? (raw as Issue[]) : got ? [...got.start, ...got.wait].filter((i) => !failed.has(keyOf(i))) : null;
  const changed: string[] = [];
  if (saved) {
    const now = new Set(saved.map(keyOf));
    const skipped = new Map<string, RunEntry>((got?.skipped ?? []).map((e) => [keyOf(e), e]));
    for (const i of was) {
      if (now.has(keyOf(i)) || failed.has(keyOf(i))) continue;
      const why = skipped.get(keyOf(i))?.why;
      changed.push(`${nameOf(i)} left the run${why ? ` (${trim(why)})` : ""}`);
    }
    const joined = saved.filter((i) => !wasKeys.has(keyOf(i))).map(nameOf);
    if (joined.length) changed.push(`${joined.join(", ")} joined it`);
  }
  if (got) {
    const now = new Set((saved ?? []).map(keyOf));
    const startWas = new Set(shown.start.map(keyOf));
    for (const e of got.wait) if (startWas.has(keyOf(e)) && now.has(keyOf(e))) changed.push(`${nameOf(e)} now waits instead of starting${e.why ? ` (${trim(e.why)})` : ""}`);
    for (const e of got.start) if (wasKeys.has(keyOf(e)) && !startWas.has(keyOf(e)) && now.has(keyOf(e))) changed.push(`${nameOf(e)} now starts at once`);
    const waitWas = new Map(shown.wait.map((e) => [keyOf(e), trim(e.why || "")] as const));
    for (const e of got.wait) {
      const before = waitWas.get(keyOf(e));
      if (before !== undefined && now.has(keyOf(e)) && trim(e.why || "") !== before) changed.push(`${nameOf(e)} now waits for another reason${e.why ? ` (${trim(e.why)})` : ""}`);
    }
    const optWas = new Set(shown.optIn.map(keyOf));
    const optNow = new Set(got.optIn.map(keyOf));
    const labelled = got.optIn.filter((i) => !optWas.has(keyOf(i)) && now.has(keyOf(i))).map(nameOf);
    if (labelled.length) changed.push(`${labelled.join(", ")} also took the opt-in label`);
    const had = shown.optIn.filter((i) => !optNow.has(keyOf(i)) && now.has(keyOf(i)) && !failed.has(keyOf(i))).map(nameOf);
    if (had.length) changed.push(`${had.join(", ")} no longer needed the opt-in label, so the run did not add it`);
  }
  if (changed.length) out.lines.push(`The flow changed after the preview: ${changed.join("; ")}.`);
  for (const { name, why } of failed.values()) out.lines.push(`${name} could not be opted in, so it stays out of the run: ${why}.`);
  out.lines.push(...pickLines(out.id, r?.pick));
  return out;
}

export const partial = (o: Outcome) => o.lines.length > 0;
