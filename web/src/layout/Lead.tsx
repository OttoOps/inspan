import { useRef, type ReactNode } from "react";
import { Icon, type IconName } from "./icons";
import "./lead.css";

export type LeadTone = "moving" | "blocked" | "stalled" | "needs" | "waiting" | "done" | "news";

export function Tick({ n }: { n: number | string }) {
  const first = useRef(n);
  return (
    <span key={n} className="tick num" data-ticked={first.current === n ? undefined : ""}>
      {n}
    </span>
  );
}

export function Lead({
  id,
  tone,
  focus,
  rest = "",
  children,
  sub,
}: {
  id?: string;
  tone?: LeadTone | undefined;
  focus: number | string;
  rest?: ReactNode;
  sub?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="lead" data-state={tone}>
      <h3 className="lead-h" id={id}>
        <strong>
          <Tick n={focus} />
        </strong>
        {rest}
      </h3>
      {sub ? <p className="lead-s">{sub}</p> : null}
      {children}
    </div>
  );
}

export interface JumpCount {
  key: string;
  count: number | string | null;
  word: string;
  tail?: string;
  label: string;
  tone: LeadTone;
  icon?: IconName;
  title?: string;
  open?: boolean;
  go: ((from: HTMLElement) => void) | null;
}

export function JumpCounts({ rows, label, className = "", itemClass = "" }: { rows: readonly JumpCount[]; label: string; className?: string; itemClass?: string }) {
  return (
    <ul className={`jump-counts ${className}`.trim()} aria-label={label}>
      {rows.map((r) => {
        const body = (
          <>
            {r.icon ? <Icon name={r.icon} /> : null}
            <span className="jump-count-n" aria-hidden={r.count === null || undefined}>
              {r.count === null ? "–" : <Tick n={r.count} />}
            </span>
            <span className="jump-count-w" aria-hidden={r.count === null || undefined}>
              {` ${r.word}`}
              {r.tail ? <> <span className="jump-count-tail">{r.tail}</span></> : null}
            </span>
            {r.count === null ? <span className="sr">{`${[r.word, r.tail].filter(Boolean).join(" ")}: unknown`}</span> : null}
          </>
        );
        return (
          <li key={r.key} className={`jump-count ${itemClass}`.trim()} data-state={r.tone} data-jump-count={r.key}>
            {r.go ? (
              <button type="button" className="jump-count-b" aria-label={r.label} aria-expanded={r.open} title={r.title} onClick={(e) => r.go?.(e.currentTarget)}>
                {body}
                <Icon name={r.open ? "collapse" : "chevron"} small />
              </button>
            ) : (
              <span className="jump-count-b" title={r.title}>
                {body}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}
