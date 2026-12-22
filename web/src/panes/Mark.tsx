import type { ReactNode } from "react";
import "./marks.css";

export type MarkState =
  | "need"
  | "fail"
  | "run"
  | "wait"
  | "launch"
  | "pause"
  | "idle"
  | "done"
  | "adv"
  | "pr-open"
  | "pr-queued"
  | "pr-closed"
  | "pr-merged"
  | "pr-green"
  | "pr-review"
  | "alert"
  | "external";

const S = { fill: "none", stroke: "currentColor" } as const;
const round = { strokeLinecap: "round", strokeLinejoin: "round" } as const;

const PR_BRANCH = (
  <g fill="none" stroke="currentColor" strokeWidth="1.4">
    <circle cx="3" cy="2.5" r="1.4" />
    <circle cx="3" cy="9.5" r="1.4" />
    <circle cx="9" cy="9.5" r="1.4" />
    <path d="M3 4v4M9 8V5.2c0-.9-.6-1.5-1.5-1.5H5.6" />
  </g>
);

const SHAPES: Record<MarkState, ReactNode> = {
  need: <path d="M6 .8 11.2 6 6 11.2.8 6z" fill="currentColor" />,
  fail: <path d="M2 2l8 8M10 2l-8 8" {...S} strokeWidth="2.2" {...round} />,
  run: (
    <>
      <circle cx="6" cy="6" r="4.6" {...S} strokeWidth="1.6" />
      <path d="M6 1.4a4.6 4.6 0 0 1 0 9.2z" fill="currentColor" />
    </>
  ),
  wait: <circle cx="6" cy="6" r="4.6" {...S} strokeWidth="1.8" strokeDasharray="1.8 2.2" />,
  launch: (
    <>
      <circle cx="6" cy="6" r="4.6" {...S} strokeWidth="1.6" strokeDasharray="2.4 1.6" />
      <circle cx="6" cy="6" r="1.6" fill="currentColor" />
    </>
  ),
  pause: <path d="M3.75 2v8M8.25 2v8" {...S} strokeWidth="2.4" {...round} />,
  idle: <circle cx="6" cy="6" r="4.4" {...S} strokeWidth="1.4" />,
  done: <path d="M1.5 6.5l3 3 6-7" {...S} strokeWidth="2" {...round} />,
  adv: <circle cx="6" cy="6" r="4.2" fill="currentColor" />,
  "pr-open": PR_BRANCH,
  "pr-queued": PR_BRANCH,
  "pr-closed": PR_BRANCH,
  "pr-merged": (
    <g {...S} strokeWidth="1.4">
      <circle cx="3" cy="2.5" r="1.4" />
      <circle cx="3" cy="9.5" r="1.4" />
      <circle cx="9" cy="6" r="1.4" />
      <path d="M3 4v4M3.6 3.8c.8 1.4 2 2.2 4 2.2" />
    </g>
  ),
  "pr-green": (
    <g {...S} strokeWidth="1.4">
      <circle cx="6" cy="6" r="4.8" />
      <path d="M3.7 6.1l1.6 1.6 3-3.3" {...round} />
    </g>
  ),
  "pr-review": (
    <g {...S} strokeWidth="1.4">
      <circle cx="6" cy="6" r="4.8" />
      <path d="M6 3.4V6l1.8 1.3" {...round} />
    </g>
  ),
  alert: (
    <g {...S}>
      <path d="M6 1.4 11 10.4H1z" strokeWidth="1.4" strokeLinejoin="round" />
      <path d="M6 4.6v2.6M6 8.7v.1" strokeWidth="1.5" strokeLinecap="round" />
    </g>
  ),
  external: (
    <g {...S} strokeWidth="1.4" {...round}>
      <path d="M6.8 1.6h3.6v3.6M10.4 1.6 5.6 6.4" />
      <path d="M8.8 7.4v3H1.6V3.2h3" />
    </g>
  ),
};

const HOUR = 60;

function Fresh({ mins }: { mins: number }) {
  const gone = Math.max(0, Math.min(HOUR, mins));
  return (
    <>
      <circle cx="6" cy="6" r="4.9" {...S} strokeWidth="1.6" opacity=".28" />
      <circle className="mark-fresh" cx="6" cy="6" r="4.9" {...S} strokeWidth="1.6" pathLength={HOUR} strokeDasharray={`${HOUR - gone} ${HOUR}`} strokeDashoffset={-gone} transform="rotate(-90 6 6)" />
      <path d="M6 3.2a2.8 2.8 0 0 1 0 5.6z" fill="currentColor" />
    </>
  );
}

export function Glyph({ state, mins }: { state: MarkState; mins?: number | null }) {
  return (
    <svg className="mark-ico" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
      {state === "run" && mins != null ? <Fresh mins={mins} /> : SHAPES[state]}
    </svg>
  );
}

export function Mark({ state, word, pill = false, mins }: { state: MarkState; word: string; pill?: boolean; mins?: number | null }) {
  return (
    <span className={`mark s-${state}${pill ? " spill" : ""}`} data-mark={state}>
      <Glyph state={state} mins={mins} />
      <span className="mark-w">{word}</span>
    </span>
  );
}
