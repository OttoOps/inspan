import { useMemo, type ReactNode } from "react";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { Icon } from "../layout/icons";
import { still } from "../layout/spring";
import { Lead, type LeadTone } from "../layout/Lead";
import { age } from "./needs";
import { taskTitle } from "./glanceBrief";
import type { NewBy, NewGroup, NewShow } from "./newIssues";
import { ageShapeOf, clusterSimilar, type LaunchRoom } from "./triageJudge";
import { SimilarGlyph } from "./TriageGlyphs";

const DAY = 86_400_000;

export type LaneTo = { group: string } | { row: string };

const filedAt = (i: NewIssueView) => Date.parse((i.dismissed ? i.dismissedAt : i.at) ?? "");

const SAYS: Readonly<Record<NewShow | "dismissed", readonly [string, string, LeadTone]>> = {
  triage: ["to triage", "to triage", "news"],
  unverified: ["to verify", "to verify", "waiting"],
  routed: ["routed", "routed", "moving"],
  closed: ["closed", "closed", "done"],
  all: ["in all", "in all", "news"],
  dismissed: ["dismissed", "dismissed", "waiting"],
};

export function TriageLead({
  groups,
  by,
  show,
  dismissed,
  now,
  room,
  showRoom = false,
  onLane,
  clear,
  right,
}: {
  groups: readonly NewGroup[];
  by: NewBy;
  show: NewShow;
  dismissed: boolean;
  now: number;
  room?: LaunchRoom | null;
  showRoom?: boolean;
  onLane: (to: LaneTo, calm: boolean) => void;
  clear?: ReactNode;
  right?: ReactNode;
}) {
  const rows = useMemo(() => groups.flatMap((g) => g.rows), [groups]);
  const clusters = useMemo(() => clusterSimilar(rows), [rows]);
  const n = rows.length;
  const [one, many, tone] = SAYS[dismissed ? "dismissed" : show];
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

  if (!n && !clear && !right) return null;

  return (
    <div className="ni-lead">
      {clear ? (
        <div className="ni-lead-main">{clear}</div>
      ) : n > 0 ? (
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
                    <b className="num">{today}</b> new
                  </>
                ) : (
                  "0 new"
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
                    <span className="ni-key-old" title={oldest ? `Oldest waiting ${oldest}` : undefined}>
                      <b className="num">{agingCount}</b> waiting 4d+
                    </span>
                  </>
                ) : oldest && n > 1 ? (
                  <>
                    {" · oldest "}
                    <b className="num">{oldest}</b>
                  </>
                ) : null}
                {showRoom && room && !dismissed && show === "triage" ? (
                  <span className="ni-lead-room" data-tone={room.tone} title={room.detail}>
                    {" · "}
                    <span className="ni-lead-room-dot" aria-hidden="true" />
                    {room.tone === "full" ? "cap full" : room.tone === "tight" ? `${room.free} ${room.free === 1 ? "slot" : "slots"} left` : "room to start"}
                  </span>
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
      ) : null}
      {right ? <div className="ni-lead-right">{right}</div> : null}
    </div>
  );
}
