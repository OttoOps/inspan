import { useMemo } from "react";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { Icon } from "../layout/icons";
import { still } from "../layout/spring";
import { Lead, JumpCounts, type LeadTone, type JumpCount } from "../layout/Lead";
import { age } from "./needs";
import { taskTitle } from "./glanceBrief";
import type { NewBy, NewGroup, NewShow } from "./newIssues";
import { ageShapeOf, clusterSimilar } from "./triageJudge";
import { SimilarGlyph } from "./TriageGlyphs";

const DAY = 86_400_000;
const LANES = 6;

export interface Lane {
  key: string;
  name: string;
  full: string;
  count: number;
  tone?: LeadTone;
  to: { group: string } | { row: string };
}

const KIND_TONE: Readonly<Record<string, LeadTone>> = { broken: "blocked", experience: "news", upkeep: "waiting", unsorted: "waiting" };

const filedAt = (i: NewIssueView) => Date.parse((i.dismissed ? i.dismissedAt : i.at) ?? "");

export function lanesOf(groups: readonly NewGroup[], by: NewBy, now: number): Lane[] {
  if (by === "newest") {
    const rows = groups.flatMap((g) => g.rows);
    const bands: readonly [string, (t: number) => boolean][] = [
      ["today", (t) => now - t < DAY],
      ["this week", (t) => now - t >= DAY && now - t < 7 * DAY],
      ["older", (t) => !(now - t < 7 * DAY)],
    ];
    return bands.flatMap(([name, fits]) => {
      const hit = rows.filter((i) => fits(filedAt(i)));
      return hit[0] ? [{ key: name, name, full: name, count: hit.length, to: { row: hit[0].id } }] : [];
    });
  }
  if (by === "kind")
    return groups.map((g) => ({ key: g.id, name: g.name.toLowerCase(), full: g.name, count: g.rows.length, tone: KIND_TONE[g.id] ?? "waiting", to: { group: g.id } }));
  const last = (g: NewGroup) => (by === "repo" ? (g.name.split("/").pop() ?? g.name) : g.name);
  const seen = new Map<string, number>();
  for (const g of groups) seen.set(last(g), (seen.get(last(g)) ?? 0) + 1);
  const lanes = groups.map((g) => ({ key: g.id, name: (seen.get(last(g)) ?? 0) > 1 ? g.name : last(g), full: g.name, count: g.rows.length, to: { group: g.id } }));
  if (lanes.length <= LANES) return lanes;
  const rest = lanes.slice(LANES - 1);
  const word = `in ${rest.length} more`;
  return [...lanes.slice(0, LANES - 1), { key: "+rest", name: word, full: word, count: rest.reduce((n, l) => n + l.count, 0), to: rest[0]!.to }];
}

const SAYS: Readonly<Record<NewShow | "dismissed", readonly [string, string, LeadTone]>> = {
  triage: ["report to sort", "reports to sort", "news"],
  unverified: ["report to verify", "reports to verify", "waiting"],
  routed: ["report already routed", "reports already routed", "moving"],
  closed: ["closed report", "closed reports", "done"],
  all: ["report in all", "reports in all", "news"],
  dismissed: ["dismissed report", "dismissed reports", "waiting"],
};

const LANE_LABEL: Readonly<Record<NewBy, string>> = {
  kind: "Reports by kind",
  repo: "Reports by repository",
  thread: "Reports by filing thread",
  newest: "Reports by age",
};

export function TriageLead({
  groups,
  by,
  show,
  dismissed,
  now,
  onLane,
}: {
  groups: readonly NewGroup[];
  by: NewBy;
  show: NewShow;
  dismissed: boolean;
  now: number;
  onLane: (to: Lane["to"], calm: boolean) => void;
}) {
  const rows = useMemo(() => groups.flatMap((g) => g.rows), [groups]);
  const clusters = useMemo(() => clusterSimilar(rows), [rows]);
  const n = rows.length;
  const [one, many, tone] = SAYS[dismissed ? "dismissed" : show];
  if (!n) return null;
  const times = rows.map(filedAt).filter(Number.isFinite);
  const today = times.filter((t) => now - t < DAY).length;
  const agingCount = rows.filter((r) => {
    const b = ageShapeOf(r.dismissed ? r.dismissedAt : r.at, now).band;
    return b === "aging" || b === "stale";
  }).length;
  const simCount = clusters.clusters.reduce((sum, c) => sum + c.size, 0);
  const newest = by === "newest" || n < 2 ? null : rows.reduce((a, b) => (filedAt(b) > filedAt(a) ? b : a));
  const last = newest && newest.id !== rows[0]?.id ? newest : null;
  const lastAge = last ? age((last.dismissed ? last.dismissedAt : last.at) ?? "", now) : "";
  const oldest = times.length ? age(new Date(Math.min(...times)).toISOString(), now) : "";
  const lanes = lanesOf(groups, by, now);
  const jumps: JumpCount[] = lanes.map((l) => ({
    key: l.key,
    count: l.count,
    word: l.count === 1 && l.key === "experience" ? "improvement" : l.name,
    label: `Go to ${l.full}, ${l.count} ${l.count === 1 ? "report" : "reports"}`,
    tone: l.tone ?? tone,
    title: l.full,
    go: () => onLane(l.to, still()),
  }));
  return (
    <div className="ni-lead">
      <div className="ni-lead-main">
        <Lead
          tone={tone}
          focus={n}
          rest={` ${n === 1 ? one : many}`}
          sub={
            <>
              {today ? (
                <>
                  <span className="ni-key-new" aria-hidden="true" />
                  <b className="num">{today}</b> new today
                </>
              ) : (
                "None new today"
              )}
              {simCount ? (
                <>
                  {" · "}
                  <SimilarGlyph />
                  <b className="num">{simCount}</b> similar
                </>
              ) : null}
              {agingCount ? (
                <>
                  {" · "}
                  <span className="ni-key-old">
                    <b className="num">{agingCount}</b> waiting 4d+
                  </span>
                </>
              ) : oldest && n > 1 ? (
                <>
                  {" · oldest "}
                  <b className="num">{oldest}</b>
                </>
              ) : null}
              {last ? (
                <span className="ni-last-wrap">
                  {" · "}
                  <button
                    type="button"
                    className="ni-last"
                    title={last.title ?? undefined}
                    aria-label={`Latest: ${taskTitle(last.title ?? last.label)}, ${last.label}, ${lastAge}. Go to it`}
                    onClick={() => onLane({ row: last.id }, still())}
                  >
                    <span className="ni-latest">Latest</span>{" "}
                    <span className="num">
                      {last.label}
                      {lastAge ? ` (${lastAge.replace(/ \d+m$/, "")})` : ""}
                    </span>
                    <Icon name="chevron" small />
                  </button>
                </span>
              ) : null}
            </>
          }
        />
      </div>
      {jumps.length > 1 ? <JumpCounts rows={jumps} label={LANE_LABEL[by]} /> : null}
    </div>
  );
}
