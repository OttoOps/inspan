import { useId, useRef } from "react";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import { Icon } from "../layout/icons";
import { useBoard } from "../store/react";
import { doneOf, type GlanceRow, type Kept } from "./initiatives";

interface Entry {
  id: string;
  name: string;
  progress: string;
  label: string;
  done: number;
  total: number | null;
  blocked: boolean;
  status: string;
  inspect: boolean;
}

function entry({ x, gone }: Kept<GlanceRow>): Entry {
  const d = doneOf(x);
  const blocked = !gone && x.overview.mark === "fail";
  return {
    id: x.id, name: x.name, progress: gone ? "" : d.n + d.rest, label: gone ? "" : d.label,
    done: x.done, total: !gone && d.bar && !x.more ? x.total : null, blocked,
    status: gone ? "No longer listed" : blocked ? "Blocked" : x.workers ? `${x.workers} active` : x.overview.word,
    inspect: !gone,
  };
}

function completedEntry(r: InitiativeRollup): Entry[] {
  const { total, done, moreSubIssues } = r.progress;
  if (!total || done !== total || moreSubIssues || r.progress.blocked || r.progress.failed) return [];
  return [{ id: r.id, name: r.name, done, total, blocked: false, status: "Completed", inspect: false,
    progress: `${done}/${total}`, label: `${done} of ${total} done` }];
}

const COLORS = [["var(--pg-mint)", "var(--s3)"], ["var(--pg-sky)", "var(--blue)"], ["var(--pg-violet)", "var(--s4)"]] as const;

function Rings({ entries, onPick }: { entries: Entry[]; onPick: (id: string) => void }) {
  const id = useId();
  const sized = entries.every((e) => e.total !== null);
  const value = sized ? entries.reduce((n, e) => n + e.done, 0) : entries.length;
  return (
    <svg className="pg-rings" viewBox="0 0 200 200" aria-hidden="true">
      {entries.map((e, index) => {
        const r = 88 - index * 22;
        const part = e.total ? Math.max(0, Math.min(1, e.done / e.total)) : 0;
        const angle = Math.PI * 2 * part;
        const [start, end] = COLORS[index]!;
        return (
          <g key={e.id} fill="none" strokeWidth="18">
            <linearGradient id={id + index} x1="0" x2="0" y1="0" y2="1">
              <stop stopColor={start} />
              <stop offset="1" stopColor={end} />
            </linearGradient>
            <circle cx="100" cy="100" r={r} stroke={start} strokeOpacity=".15" strokeDasharray={e.total ? undefined : "3 7"} />
            {part > 0 ? (
              <>
                <circle cx="100" cy="100" r={r} transform="rotate(-90 100 100)" stroke={`url(#${id}${index})`} strokeLinecap="round" pathLength="100" strokeDasharray={`${part * 100} 100`} />
                <circle cx={100 + r * Math.sin(angle)} cy={100 - r * Math.cos(angle)} r="5" fill="var(--header-fg)" />
              </>
            ) : null}
            {e.inspect ? (
              <circle className="pg-ring-hit" cx="100" cy="100" r={r} strokeWidth="22" onClick={() => onPick(e.id)}>
                <title>{`Inspect ${e.name}`}</title>
              </circle>
            ) : null}
          </g>
        );
      })}
      <text x="100" y="101" fill="var(--header-fg)" textAnchor="middle" fontWeight="700" fontSize={value > 999 ? 20 : 31}>{value}</text>
      <text x="100" y="119" fill="var(--pg-muted)" textAnchor="middle" fontSize="15">{sized ? "done" : "shown"}</text>
    </svg>
  );
}

interface OverviewProps {
  slots: Kept<GlanceRow>[];
  completed: InitiativeRollup[];
  filtered: boolean;
  uncertain: boolean;
  onInspect: (id: string, from: HTMLElement) => void;
  onAll: () => void;
}

export function GlanceOverview({ slots, completed, filtered, uncertain, onInspect, onAll }: OverviewProps) {
  const running = useBoard((s) => s.board?.capacity?.activeRunningWorkers);
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const inspectRing = (id: string) => {
    const button = buttons.current.get(id);
    if (button) onInspect(id, button);
  };
  const rows = slots.map(entry);
  const partial = uncertain || slots.some((s) => s.gone);
  const blocked = rows.filter((x) => x.blocked);
  const entries = (rows.length || filtered || partial ? rows : completed.flatMap(completedEntry)).slice(0, COLORS.length);
  if (blocked[0] && !entries.some((e) => e.blocked)) entries[entries.length - 1] = blocked[0];
  return (
    <section className="pg-hero" aria-label="Initiative progress">
      <div className="pg-summary">
        <h2>Initiatives</h2>
        <span title="Running workers across the board">
          <Icon name="activity" />
          {running ?? "?"} running
        </span>
        <span data-warn={blocked.length || partial ? "" : undefined}>
          <Icon name={blocked.length || partial ? "blocker" : "clear"} small />
          {blocked.length ? `${blocked.length} blocked` : partial ? "Unconfirmed" : "No blocks"}
        </span>
      </div>
      {partial || filtered ? <p>{[partial && "Last known", filtered && "Filtered initiatives · running is board-wide"].filter(Boolean).join(" · ")}</p> : null}
      {entries.length ? (
        <div className="pg-chart">
          <div className="pg-dial">
            {rows.length ? (
              <button type="button" onClick={onAll} aria-label={`View all ${rows.length} initiatives`}>
                {rows.length > entries.length ? <span>All {rows.length} ›</span> : null}
              </button>
            ) : null}
            <Rings entries={entries} onPick={inspectRing} />
          </div>
          <div className="pg-legend">
            {entries.map((e) => {
              const label = (
                <>
                  <b>{e.name.replace(/^Epic: +/i, "")}</b>
                  <span><strong aria-label={e.label}>{e.progress}</strong> <span data-blocked={e.blocked ? "" : undefined}>{e.status}</span></span>
                </>
              );
              return e.inspect ? (
                <button
                  key={e.id}
                  ref={(node) => {
                    if (node) buttons.current.set(e.id, node);
                    else buttons.current.delete(e.id);
                  }}
                  type="button"
                  title={e.name}
                  onClick={(event) => onInspect(e.id, event.currentTarget)}
                >
                  {label}<Icon name="chevron" small />
                </button>
              ) : <div key={e.id}>{label}</div>;
            })}
          </div>
        </div>
      ) : <p>{filtered ? "No matching initiatives" : partial ? "No progress available" : "No active initiatives"}</p>}
    </section>
  );
}
