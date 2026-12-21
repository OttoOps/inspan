import { createContext, useContext, useId, useLayoutEffect, useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { activityLabel, glanceState, workReason } from "./glance";
import { taskTitle } from "./glanceBrief";
import { doneOf, type GlanceRow } from "./initiatives";

type Inspect = (id: string, from: HTMLElement) => void;

export const ProjectDisclosure = createContext<{
  open: string | null;
  select: (key: string | null) => void;
} | null>(null);

interface Summary {
  label?: string;
  reason?: string;
  gone?: boolean;
}

const parts = (text = "") => text.replace(/\s+/g, " ").trim().split(" · ").filter(Boolean);

function ProjectFacts({ row, summary }: { row: GlanceRow; summary: Summary }) {
  const dep = row.dependency;
  const name = row.name.replace(/^Epic:\s+/i, "") || row.name;
  const work = row.idleTask && taskTitle(row.idleTask.title);
  const visible = new Set(parts(summary.reason));
  const facts = parts(workReason(row)).filter(part => !visible.has(part));
  const tickets = row.tickets.map(t => t.label).filter(t => !visible.has(t) && !facts.includes(t));
  return (
    <>
      {name !== summary.label && row.name !== summary.label ? <p className="pg-full-name">{name}</p> : null}
      {row.stale ? <strong>Last known progress</strong> : null}
      {dep ? (
        <>
          <p>{dep.issue.title} <span className="pg-ref">{dep.issue.id}</span></p>
          <strong>Blocked by</strong>
          <ul>
            {dep.requirements.slice(0, 3).map(r => (
              <li key={r.id}>
                {r.title ? <>{r.title} <span className="pg-ref">{r.id}</span></> : r.id}
                {r.basePr ? ` · Stacked on PR #${r.basePr}` : null}
              </li>
            ))}
          </ul>
          {dep.requirements.length > 3 ? <p>{dep.requirements.length - 3} more in the full inspector</p> : null}
          {dep.unlisted ? <p>Some dependencies are not listed.</p> : null}
          {row.stall && row.stall !== summary.reason ? <p>{row.stall}</p> : null}
          {row.motion ? <p>{activityLabel(row)} · {row.motion}</p> : null}
          {row.delay ? <p>{row.delay}</p> : null}
        </>
      ) : (
        <>
          {work && work !== summary.label && !visible.has(work) && !facts.includes(work) ? <p>{work}</p> : null}
          {facts.length ? <p>{facts.join(" · ")}</p> : null}
          {tickets.length ? <p className="pg-ref">{tickets.slice(0, 3).join(" · ")}{tickets.length > 3 ? ` +${tickets.length - 3} more` : null}</p> : null}
        </>
      )}
      <p className="pg-facts-progress">{doneOf(row).label}</p>
    </>
  );
}

export function useProjectDetails(row: GlanceRow, inspect: Inspect, summary: Summary = {}) {
  const { gone } = summary;
  const disclosure = useContext(ProjectDisclosure);
  const id = useId();
  const key = JSON.stringify([id, row.id]);
  const expanded = disclosure?.open === key;
  const trigger = useRef<HTMLButtonElement>(null);
  const details = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (!expanded) return;
    const pane = details.current?.closest<HTMLElement>(".pane-body");
    const row = trigger.current?.closest("tr");
    if (!pane || !row || !details.current) return;
    const bounds = pane.getBoundingClientRect();
    const room = row.getBoundingClientRect().top - bounds.top - (parseFloat(getComputedStyle(pane).scrollPaddingTop) || 0);
    const clipped = details.current.getBoundingClientRect().bottom - bounds.bottom;
    if (clipped > 0 && room > 0) pane.scrollTop += Math.min(clipped + 8, room);
  }, [expanded]);
  const close = () => {
    disclosure?.select(null);
    trigger.current?.focus({ preventScroll: true });
  };
  const escape = (event: KeyboardEvent) => {
    if (!expanded || event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    event.stopPropagation();
    close();
  };
  const toggle = (event: MouseEvent<HTMLButtonElement>) => {
    if (gone) return;
    if (!disclosure) return inspect(row.id, event.currentTarget);
    event.currentTarget.focus({ preventScroll: true });
    disclosure.select(expanded ? null : key);
  };
  return {
    inline: !!disclosure,
    trigger: {
      ref: trigger,
      "aria-controls": expanded ? id : undefined,
      "aria-expanded": disclosure ? expanded : undefined,
      onClick: toggle,
      onKeyDown: escape,
    },
    panel: expanded ? (
      <section id={id} ref={details} className="pg-facts" aria-label={`${row.name} details`} data-state={glanceState(row)} onKeyDown={escape}>
        {gone ? <p role="status">Project changed. Previous details shown.</p> : null}
        <ProjectFacts row={row} summary={summary} />
        <div className="pg-facts-actions">
          <button type="button" aria-disabled={gone || undefined} onClick={gone ? undefined : e => inspect(row.id, e.currentTarget)} aria-haspopup="dialog">Open full inspector</button>
          <button type="button" onClick={close}>Collapse</button>
        </div>
      </section>
    ) : null,
  };
}

interface ProjectButtonProps {
  row: GlanceRow;
  label?: string;
  gone?: boolean;
  className?: string;
  title?: string;
  onInspect: Inspect;
  children: ReactNode;
}

export function ProjectButton({ row, label, gone, className, title, onInspect, children }: ProjectButtonProps) {
  const details = useProjectDetails(row, onInspect, { gone, label });
  return (
    <>
      <button type="button" className={className} title={title} aria-disabled={gone || undefined} {...details.trigger}>
        {children}
      </button>
      {details.panel}
    </>
  );
}
