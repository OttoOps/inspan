import { useLayoutEffect, useRef, type ReactNode } from "react";
import { Icon } from "../layout/icons";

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
    <section className="wf-sec" id={`wf-sec-${id}`} aria-labelledby={`wf-${id}-h`}>
      <details ref={fold} className="wf-fold">
        <summary>
          <span className="wf-heading">
            <span id={`wf-${id}-h`} role="heading" aria-level={4} tabIndex={-1}>{title}</span>
            <span className="wf-meta">{description}</span>
          </span>
          <span className="wf-curs">
            {problem && <span className="wf-err">Needs attention</span>}
            {saving ? <span className="wf-msg">Saving…</span> : dirty && <span className="wf-warn">Unsaved</span>}
            <span className="wf-cur" id={`wf-${id}-cur`}>{current}</span>
            {detail && <span className="wf-meta" id="wf-reviewer-cur">Reviewer · {detail}</span>}
          </span>
          <Icon name="chevron" />
        </summary>
        <div className="wf-editor">{children}</div>
      </details>
    </section>
  );
}
