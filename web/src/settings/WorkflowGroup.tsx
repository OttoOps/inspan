import { useLayoutEffect, useRef, type ReactNode } from "react";
import { SectionSummary } from "./SectionSummary";

interface Props {
  id: string;
  title: string;
  description: string;
  current: string;
  detail?: string;
  dirty: boolean;
  problem: boolean;
  saving: boolean;
  children: ReactNode;
}

export function WorkflowGroup({ id, title, description, current, detail, dirty, problem, saving, children }: Props) {
  const fold = useRef<HTMLDetailsElement>(null);
  useLayoutEffect(() => {
    if (fold.current && (dirty || problem || fold.current.querySelector(".wf-rov[open]"))) fold.current.open = true;
  }, [dirty, problem]);
  return (
    <section className="wf-sec conf-inset" id={`wf-sec-${id}`} aria-labelledby={`wf-${id}-h`}>
      <details ref={fold} className="wf-fold">
        <SectionSummary id={`wf-${id}-h`} title={title} description={description}>
          {problem && <span className="wf-err">Needs attention</span>}
          {saving ? <span className="wf-msg">Saving…</span> : dirty && <span className="wf-warn">Unsaved</span>}
          <span id={`wf-${id}-cur`}>{current}</span>
          {detail && <span className="wf-meta" id="wf-reviewer-cur">Reviewer · {detail}</span>}
        </SectionSummary>
        <div className="wf-editor">{children}</div>
      </details>
    </section>
  );
}
