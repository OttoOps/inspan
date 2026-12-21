import { useId, useLayoutEffect, useRef } from "react";
import { Icon } from "../layout/icons";
import { glanceState, STATUS_LABEL, type glancePortfolio, type GlanceList } from "./glance";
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
  const blocked = !gone && x.mark === "fail";
  const state = glanceState(x);
  const running = x.workers.length ? `${x.workers.length} running` : "";
  const label = blocked ? "Blocked" : state === "stalled" ? "Stalled" : state === "needs" ? "Needs you" : x.stale ? "Status unconfirmed" : "";
  return {
    id: x.id, name: x.name, progress: gone ? "" : d.n + d.rest, label: gone ? "" : d.label,
    done: x.done, total: !gone && d.bar && !x.more ? x.total : null, blocked,
    status: gone ? "No longer listed" : [label, running].filter(Boolean).join(" · ") || x.word,
    inspect: !gone,
  };
}

const COLORS = [["var(--pg-mint)", "var(--s3)"], ["var(--pg-sky)", "var(--blue)"], ["var(--pg-violet)", "var(--s4)"]] as const;

function Rings({ entries, onPick }: { entries: Entry[]; onPick: (id: string) => void }) {
  const id = useId();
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
            <circle className={e.inspect ? "pg-ring-hit" : undefined} data-ring={e.id} cx="100" cy="100" r={r} strokeWidth="22"
              pointerEvents="stroke" stroke="transparent" onClick={e.inspect ? () => onPick(e.id) : undefined}>
              {e.inspect ? <title>{`Inspect ${e.name}`}</title> : null}
            </circle>
          </g>
        );
      })}
    </svg>
  );
}

interface OverviewProps {
  lists: ReturnType<typeof glancePortfolio>;
  filtered: boolean;
  uncertain: boolean;
  onInspect: (id: string, from: HTMLElement) => void;
  status: OverviewProps["lists"]["statuses"][number] | undefined;
  refresh: () => void;
  onShow: (list: GlanceList, stay?: boolean) => void;
}

export function GlanceOverview({ lists, status, refresh, filtered, uncertain, onInspect, onShow }: OverviewProps) {
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const inspectRing = (id: string) => {
    const button = buttons.current.get(id);
    if (button) onInspect(id, button);
  };
  const rows = status?.items ?? lists.included.items;
  const partial = uncertain || lists.stale;
  const total = lists.all.count;
  const blocked = lists.statuses.some(({ state, count }) => state === "blocked" && count > 0);
  const workers = lists.workers.count;
  const tickets = lists.tickets.count;
  const control = (list: "current" | "tickets" | "workers") => ({
    disabled: !lists[list].items.length,
    "aria-disabled": !lists[list].count || undefined,
    onClick: () => { if (lists[list].count) onShow(list); },
  });
  const view = status?.state ?? lists.scope;
  const dial = useRef<HTMLDivElement>(null);
  const chart = useRef<{ view: GlanceList; keys: string[] } | null>(null);
  const held = lists.held && chart.current?.view === view
    ? chart.current.keys.flatMap(key => rows.find(row => row.key === key) ?? [])
    : [];
  const slots = held.length === Math.min(rows.length, COLORS.length) ? held : rows.slice(0, COLORS.length);
  const liveBlock = ({ x, gone }: Kept<GlanceRow>) => !gone && x.mark === "fail";
  const firstBlock = rows.find(liveBlock);
  if (firstBlock && !slots.some(liveBlock)) {
    const ring = dial.current?.querySelector("[data-ring]:hover")?.getAttribute("data-ring");
    const free = ({ key }: Kept<GlanceRow>) => key !== ring && !buttons.current.get(key)?.matches(":focus, :hover");
    const gone = slots.findLastIndex(slot => slot.gone && free(slot));
    const index = gone >= 0 ? gone : slots.findLastIndex(free);
    if (index >= 0) slots[index] = firstBlock;
  }
  useLayoutEffect(() => {
    chart.current = { view, keys: slots.map(slot => slot.key) };
  });
  const entries = slots.map(entry);
  return (
    <section className="pg-hero" aria-label="Initiative progress" tabIndex={-1}>
      <div className="pg-summary">
        <div className="pg-scopes" role="group" aria-label="Work included">
          <button type="button" title="Initiatives with open tickets or queued work" aria-pressed={lists.scope === "current"} {...control("current")}>
            Current work {lists.current.count}
          </button>
          <button type="button" title="Include standalone, unstarted and completed work" aria-pressed={lists.scope === "all"} onClick={() => onShow("all")}>
            All groups {total}
          </button>
        </div>
        <div className="pg-status" role="group" aria-label="Filter by group status">
          {lists.statuses.map(({ state, count }) => (
            <button type="button" key={state} data-state={state} data-warn={state === "blocked" ? "" : undefined} aria-pressed={status?.state === state} aria-disabled={!count || undefined}
              onClick={(e) => count > 0 && onShow(status?.state === state ? lists.scope : state, e.detail === 0)}>
              {count} {state === "needs" && count === 1 ? "needs you" : STATUS_LABEL[state]}
            </button>
          ))}
          {!blocked ? <span>{partial ? "Unconfirmed" : lists.updates ? "On hold" : "No blocks"}</span> : null}
        </div>
        <div className="pg-work" role="group" aria-label="Across all matching groups">
          <button type="button" {...control("workers")}>
            <Icon name="activity" />{workers} {workers === 1 ? "worker" : "workers"} running
          </button>
          <button type="button" {...control("tickets")}>
            {tickets} open {tickets === 1 ? "ticket" : "tickets"}
          </button>
        </div>
      </div>
      {partial || filtered ? (
        <p>{[partial && "Last known", lists.stale && "Status unconfirmed", filtered && "Filtered"].filter(Boolean).join(" · ")}</p>
      ) : null}
      {entries.length ? (
        <div className="pg-chart">
          <div className="pg-dial" ref={dial}>
            {lists.updates ? (
              <button type="button" title="Show updates" aria-label="Show updates" onClick={(e) => {
                e.currentTarget.closest<HTMLElement>(".pg-hero")?.focus();
                refresh();
              }}>
                <Icon name="retry" />
              </button>
            ) : (
              <button type="button" onClick={() => onShow("all")} aria-label={`View all ${total} ${total === 1 ? "group" : "groups"}`}>
                <span>All {total}</span>
              </button>
            )}
            <Rings entries={entries} onPick={inspectRing} />
          </div>
          <div className="pg-legend">
            {entries.map((e) => (
              <button
                key={e.id}
                ref={(node) => {
                  if (node) buttons.current.set(e.id, node);
                  else buttons.current.delete(e.id);
                }}
                type="button"
                title={e.name}
                aria-disabled={!e.inspect || undefined}
                onClick={(event) => e.inspect && onInspect(e.id, event.currentTarget)}
              >
                <b>{e.name.replace(/^Epic: +/i, "")}</b>
                <span><strong aria-label={e.label}>{e.progress}</strong> <span data-blocked={e.blocked ? "" : undefined}>{e.status}</span></span>
                {e.inspect ? <Icon name="chevron" small /> : null}
              </button>
            ))}
          </div>
        </div>
      ) : <p>{filtered ? "No matching initiatives" : partial ? "No progress available" : "No initiatives"}</p>}
    </section>
  );
}
