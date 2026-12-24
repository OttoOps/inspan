import { useId, useMemo, useRef, type KeyboardEvent } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import type { Ctx } from "../inspector/model";
import { projectCue } from "../panes/projects";
import { Exits, Layer } from "../layout/Exits";
import { useGlide } from "../layout/glide";
import { Tick } from "../layout/Lead";
import { STATES, STATUS_LABEL } from "../panes/glance";
import { usePaneMemory } from "../panes/memory";
import { useDecisionSnapshot } from "../panes/Decision";
import { Glyph } from "../panes/Mark";
import { firstSlot, MAP_FOCUS, occupants, type Occupant } from "../panes/queueMap";
import { ProjectStatus } from "../panes/ProjectStatus";
import { refKey, shortRef } from "../panes/needs";
import type { RowMenuHandlers } from "../shell/RowMenu";
import { quietGroups, zoomBanner, zoomLead, zoomName, zoomOpen, zoomTarget, zoomTile, type ZGroup, type ZoomMode, type ZoomModel } from "./zoom";

const STEP: Readonly<Record<string, number>> = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, Home: -1e9, End: 1e9 };
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function zoomFocus(root: HTMLElement | null, sel: string): boolean {
  const b = root?.querySelector<HTMLElement>(sel);
  if (!b) return false;
  b.focus();
  b.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  return document.activeElement === b;
}

export const tileSel = (id: string) => `.gzn[data-group="${CSS.escape(id)}"]`;
export const xnodeSel = (id: string) => `.xnode[data-id="${CSS.escape(id)}"]`;

export function ZoomBar({
  m,
  top,
  held,
  mode,
  open,
  lead,
  onSet,
  onExpand,
  onCritical,
}: {
  m: ZoomModel;
  top: GraphNode | null;
  held: number;
  mode: ZoomMode;
  open: string | null;
  lead: GraphNode | null;
  onSet: (mode: "grouped" | "all") => void;
  onExpand: (id: string) => void;
  onCritical: () => void;
}) {
  const [, setFocus] = usePaneMemory<string | null>(MAP_FOCUS, null);
  const target = zoomTarget(m, mode, open, top);
  const scale = mode === "all" ? undefined : `${plural(m.open, "issue", "issues")} · ${plural(m.edges, "edge", "edges")} · ${plural(m.active, "active initiative", "active initiatives")}`;
  return (
    <span className="gzbar">
      <span className="ni-seg" role="group" aria-label="Graph zoom level" title={scale}>
        <button type="button" className="ni-seg-btn" aria-pressed={mode === "grouped"} onClick={() => onSet("grouped")}>
          Grouped<span className="gzn-n num">{m.groups.length}</span>
        </button>
        {mode === "expanded" && target ? (
          <button type="button" className="ni-seg-btn gzx" aria-pressed="true" title={`Expanded: ${zoomName(target)}`} onClick={() => onExpand(target.id)}>
            {`Expanded: ${zoomName(target)}`}
          </button>
        ) : null}
        <button type="button" className="ni-seg-btn" aria-pressed={mode === "all"} onClick={() => onSet("all")}>
          All issues<span className="gzn-n num">{m.nodes}</span>
        </button>
      </span>
      {top ? (
        <button type="button" className="ni-btn gzcp" aria-label={`Critical path: ${shortRef(top.id)} (${held} held)`} title={`${shortRef(top.id)} holds ${held}`} aria-pressed={!!lead && refKey(lead.id) === refKey(top.id)} onClick={() => { setFocus(top.id); onCritical(); }}>
          Critical path
        </button>
      ) : null}
    </span>
  );
}

export function GraphZoom({
  m,
  ctx,
  top,
  mode,
  open,
  trace,
  hits,
  keysOn,
  menuOn,
  inspected,
  onInspect,
  onTile,
  onCollapse,
  onCard,
}: {
  m: ZoomModel;
  ctx: Ctx;
  top: GraphNode | null;
  mode: ZoomMode;
  open: string | null;
  trace: string | null;
  hits: ReadonlySet<string> | null;
  keysOn: boolean;
  menuOn: RowMenuHandlers;
  inspected: (id: string) => boolean;
  onInspect: (id: string, el: HTMLElement) => void;
  onTile: (id: string) => void;
  onCollapse: () => void;
  onCard: ((id: string) => void) | null;
}) {
  const raw = useId();
  const head = `gz${raw.replace(/[^a-zA-Z0-9_-]/g, "")}-h`;
  const banner = zoomBanner(m, top, ctx);
  const g = mode === "expanded" ? m.groups.find((x) => x.id === open) : undefined;
  const x = g ? zoomOpen(m, g, top, trace, ctx) : null;
  const compact = mode === "expanded";
  const [focus, setFocus] = usePaneMemory<string | null>(MAP_FOCUS, null);
  const snapshot = useDecisionSnapshot();
  const byGroup = useMemo(() => {
    const map = new Map<string, Occupant[]>();
    const v = ctx.fx.view;
    if (v?.enabled && !ctx.source.graphStale) {
      for (const slot of occupants(ctx.source, v, snapshot)) {
        const id = m.owner.get(refKey(slot.id));
        if (id) map.set(id, [...(map.get(id) ?? []), slot]);
      }
    }
    return map;
  }, [m, ctx, snapshot]);
  const quiet = new Set(quietGroups(m));
  const [kept, setKept] = usePaneMemory("graph:quiet", false);
  const wanted = [...quiet].some((q) => q.id === open || (!!hits && q.nodes.some((n) => hits.has(n.id))));
  const shown = kept || wanted;
  const quietId = `${head}-quiet`;
  const tally = STATES.flatMap((s) => {
    const n = [...quiet].filter((q) => m.projects.get(q.id)?.state === s).length;
    return n ? [`${n} ${STATUS_LABEL[s]}`] : [];
  }).join(", ");
  const tiles = useRef<HTMLDivElement>(null);
  useGlide({ root: tiles, rows: ".gzn", signature: m.groups.map((x) => `${x.id}${quiet.has(x) ? "-" : "+"}`).join("\n") + shown + mode, push: shown });

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    menuOn.onKeyDown(e);
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || !(e.target instanceof Element)) return;
    const b = e.target.closest<HTMLElement>(".gzn, .xnode");
    if (!b) return;
    const step = STEP[e.key] ?? (keysOn ? { j: 1, k: -1 }[e.key] : undefined);
    if (step === undefined) return;
    const all = [...e.currentTarget.querySelectorAll<HTMLElement>(b.classList.contains("xnode") ? ".xnode" : ".gzn")];
    const i = all.indexOf(b);
    const to = all[Math.max(0, Math.min(all.length - 1, i + step))];
    if (!to) return;
    e.preventDefault();
    to.focus();
    to.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  };

  const tile = (grp: ZGroup) => {
    const t = zoomTile(m, grp, ctx);
    const on = mode === "expanded" && open === grp.id;
    const slots = byGroup.get(grp.id) ?? [];
    const pick = () => {
      const lead = zoomLead(grp, top, null, ctx);
      const first = lead?.id ?? firstSlot(slots)?.key ?? grp.live?.rows.find(r => r.cards.length)?.n?.id ?? grp.nodes.find(n => n.state !== "closed")?.id;
      setFocus(on ? null : first ?? null);
      onTile(grp.id);
    };
    const out = !!hits && !grp.nodes.some((n) => hits.has(n.id));
    const used = `${slots.length} slot${slots.length === 1 ? "" : "s"}`;
    const slotNames = slots.map(s => `${s.label} · ${s.word}`).join(", ");
    const said = `${on ? "Collapse" : "Expand"} ${t.said}${slots.length ? `. ${used}. ${slotNames}` : ""}${out ? ". outside the filter" : ""}`;
    const low = quiet.has(grp);
    const project = m.projects.get(grp.id);
    const why = project ? projectCue(project) : t.why;
    const cls = ["gzn", t.adhoc ? "adhoc" : "", on ? "on" : "", out ? "out" : "", low ? "low" : ""].filter(Boolean).join(" ");
    const edge = grp.in.length || grp.out.length ? t.note : "";
    const named = (ids: readonly string[]) => [...new Set(ids)].map((id) => m.projects.get(id)?.short ?? (id === "ad_hoc" ? "Standalone" : id)).join(" and ");
    const holds = grp.out.length ? `Holds up ${named(grp.out.map((e) => e.toG))}` : !t.why && grp.in.length ? `Waiting on ${named(grp.in.map((e) => e.fromG))}` : "";
    return (
      <button key={grp.id} type="button" className={cls} data-group={grp.id} data-key={grp.id} data-state={project?.state} aria-expanded={on} aria-label={said} title={said} onClick={pick}>
        <span className="gz1">
          <span className={t.short.includes("#") ? "iname" : "iname ttl"}>{t.short}</span>
          <ProjectStatus x={t} />
        </span>
        {!compact && slots.length ? (
          <span className="gz-slots" title={slotNames}>
            {used}
            {slots.slice(0, 5).map(s => (
              <span key={s.key} className={`s-${s.markState}`} data-focus={s.key === focus || refKey(s.id) === refKey(focus) || undefined}>
                <Glyph state={s.markState} mins={s.mins} />
              </span>
            ))}
          </span>
        ) : null}
        {compact || low ? null : (
          <span className="gz-prog">
            {t.total ? (
              <svg className="gz-bar" viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true">
                <rect height="4" width={Math.min(100, (t.done / t.total) * 100)} />
              </svg>
            ) : null}
            <span className="num">
              <Tick n={(t.facts[0] ?? "").replace(/ done$/, "")} />
            </span>
          </span>
        )}
        {(why || holds) && !compact ? (
          <span className="gz-sub">
            {why ? <span className="gz-why" title={t.why || undefined}>{why}</span> : null}
            {holds ? <span className={`gz4 ${t.tone}`} aria-hidden="true">{holds}</span> : null}
          </span>
        ) : null}
        {edge && !compact ? <span className="sr">{edge}</span> : null}
      </button>
    );
  };

  return (
    <div
      className="gz"
      data-gz={mode}
      onKeyDown={onKey}
      onContextMenu={menuOn.onContextMenu}
      onPointerDown={menuOn.onPointerDown}
      onPointerMove={menuOn.onPointerMove}
      onPointerUp={menuOn.onPointerUp}
      onPointerCancel={menuOn.onPointerCancel}
      onClickCapture={menuOn.onClickCapture}
      onTouchEnd={menuOn.onTouchEnd}
    >
      {banner ? (
        <p className={`gzbn${compact || (banner.card && onCard) ? "" : " sr"}`}>
          <span className="gzbt" title={`Critical holding edge: ${banner.text}`}>
            <b>Critical holding edge: </b>
            {banner.text}
          </span>
          {banner.card && onCard ? (
            <button type="button" className="ni-btn" data-quiet="" onClick={() => banner.card && onCard(banner.card)}>
              Go to card
            </button>
          ) : null}
        </p>
      ) : null}
      <div ref={tiles} className={`gzsum${compact ? " compact" : ""}`} role="group" aria-label="Initiatives in the graph">
        {m.groups.filter((x) => !quiet.has(x)).map(tile)}
        {quiet.size ? (
          <div className="gz-quiet">
            <button type="button" className="gz-quiet-tog" aria-expanded={shown} aria-controls={quietId} aria-disabled={wanted || undefined} onClick={() => !wanted && setKept((o) => !o)}>
              <svg className="fq-chev" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path d="M4 6l4 4 4-4" />
              </svg>
              <b>{`${quiet.size} quiet projects`}</b>
              <span>{tally}</span>
            </button>
          </div>
        ) : null}
        {quiet.size && shown ? (
          <div className="gz-quiet-list" id={quietId}>
            {[...quiet].map(tile)}
          </div>
        ) : null}
      </div>
      <Exits>
        {x && g ? (
          <Layer key="group" as="section" className="gzexp" aria-labelledby={head}>
            <div className="gzeh">
              <h3 id={head}>{x.head}</h3>
              <span className="gzeh-note" title={x.note || undefined}>
                {x.note}
              </span>
              {x.off ? <span className="gzoff">{x.off}</span> : null}
              <button type="button" className="ni-btn" data-quiet="" onClick={() => { setFocus(null); onCollapse(); }}>
                Collapse group
              </button>
            </div>
            {m.projects.get(g.id)?.why ? <p className="gz-detail">{m.projects.get(g.id)?.why}</p> : null}
            <div className="gzcols">
              {x.cols.map(([h, list], i) => (
                <section key={i} className="gzcol" data-empty={!list.length || undefined} aria-labelledby={`${head}-${i}`}>
                  <h4 id={`${head}-${i}`}>{h}</h4>
                  {list.length ? (
                    <div className="gzl">
                      {list.map((n) => {
                        const out = !!hits && !hits.has(n.id);
                        const cls = ["xnode", n.hot ? "hot" : "", n.down ? "down" : "", n.cross ? "cross" : "", n.dim ? "dim" : "", out ? "out" : ""].filter(Boolean).join(" ");
                        return (
                          <button
                            key={n.id}
                            type="button"
                            className={cls}
                            data-id={n.id}
                            data-issue={n.id}
                            data-inspected={inspected(n.id) ? "true" : undefined}
                            aria-label={`${n.said}${out ? ", outside the filter" : ""}`}
                            onClick={(e) => { setFocus(n.id); onInspect(n.id, e.currentTarget); }}
                          >
                            <span className="xk">
                              {n.label}
                              {n.tag ? <span className="xtag">{` · ${n.tag}`}</span> : null}
                            </span>
                            <span className="xt">{n.title}</span>
                            <span className="xm">{n.meta}</span>
                          </button>
                        );
                      })}
                    </div>
                  ) : (
                    <p className="gze">None</p>
                  )}
                </section>
              ))}
            </div>
          </Layer>
        ) : null}
      </Exits>
    </div>
  );
}
