import { useState } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import type { TriagePick } from "../api/board";
import { useBoard, useBoardStore } from "../store/react";
import { useInspector, type InspectTarget } from "./inspect";
import { Mark } from "./Mark";
import { safeUrl } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import { applySaid, edgeLabel, nodeById, triageFailed, triageRunning, triageTitle, type Triage, type TriageChange } from "./queue";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

type TargetOf = (n: GraphNode) => InspectTarget;

function Chip({ id, label, targetOf }: { id: string | null; label: string | null; targetOf: TargetOf }) {
  const v = useBoard((s) => s.flow.data);
  const { inspect } = useInspector();
  const n = nodeById(v, id);
  const text = n?.label || label || id || "";
  if (!n) {
    return (
      <span className="fq-chip" data-gone="" title={id ?? undefined}>
        {text}
      </span>
    );
  }
  return (
    <button type="button" className="fq-chip" aria-label={`Inspect ${text}${n.title ? `: ${n.title}` : ""}`} onClick={(e) => inspect(targetOf(n), e.currentTarget)}>
      {text}
    </button>
  );
}

function Diff({ c, targetOf }: { c: TriageChange; targetOf: TargetOf }) {
  const v = useBoard((s) => s.flow.data);
  if (c.kind === "blockedBy") {
    return (
      <span className="tr-diff">
        <Chip id={c.issue} label={c.issueLabel} targetOf={targetOf} /> blocked by <Chip id={c.target} label={c.targetLabel} targetOf={targetOf} />
      </span>
    );
  }
  if (c.kind === "parent") {
    return (
      <span className="tr-diff">
        <Chip id={c.issue} label={c.issueLabel} targetOf={targetOf} /> parent: {c.current ? <span className="meta">{`${edgeLabel(v, c.current)} -> `}</span> : null}
        <Chip id={c.target} label={c.targetLabel} targetOf={targetOf} />
      </span>
    );
  }
  return (
    <span className="tr-diff">
      <Chip id={c.issue} label={c.issueLabel} targetOf={targetOf} /> {`${c.kind === "priority" ? "priority" : "track"}: ${c.current ? `${c.current} -> ` : ""}`}
      <code>{c.value ?? ""}</code>
    </span>
  );
}

export function TriageBox({ triage, startErr, onCloseStartErr, onSaid }: { triage: Triage | null; startErr: string | null; onCloseStartErr: () => void; onSaid: (s: string) => void }) {
  const store = useBoardStore();
  const v = useBoard((s) => s.flow.data);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const targetOf = useNodeTarget();

  if (!triage) {
    if (!startErr) return null;
    return (
      <section className="tr-box" data-err="" aria-label="DAG triage proposals">
        <div className="tr-head">
          <span className="tr-title">{`Could not start DAG triage: ${startErr}`}</span>
          <button type="button" className="ni-btn" data-quiet="" onClick={onCloseStartErr}>
            Close
          </button>
        </div>
      </section>
    );
  }

  const run = (what: "apply" | "dismiss", pick: TriagePick) => {
    if (busy) return;
    setBusy(true);
    setErr(null);
    const job =
      what === "apply"
        ? store.applyTriage(triage.id, pick).then((r) => {
            if (r?.refreshError) setErr(`Applied, but refreshing the graph failed: ${r.refreshError}`);
            onSaid(applySaid(r));
          })
        : store.dismissTriage(triage.id, pick).then((r) => onSaid(r?.dismissed ? "Dismissed DAG triage." : "Skipped triage change."));
    job
      .catch((e: unknown) => {
        setErr(errText(e));
        onSaid(`${what === "apply" ? "Could not apply triage change" : "Could not dismiss triage"}: ${errText(e)}`);
      })
      .finally(() => setBusy(false));
  };
  const dim = busy || undefined;
  const errLine = (
    <>
      {startErr ? (
        <p className="tr-err tr-start-err">
          <span>{`Could not start DAG triage: ${startErr}`}</span>
          <button type="button" className="ni-btn" data-quiet="" onClick={onCloseStartErr}>
            Close
          </button>
        </p>
      ) : null}
      {err ? <p className="tr-err">{err}</p> : null}
    </>
  );

  if (triageRunning(triage)) {
    const link = safeUrl(triage.link);
    return (
      <section className="tr-box" aria-label="DAG triage proposals">
        <div className="tr-head">
          <span className="tr-title">{`Triaging DAG (${triage.issueCount} open ${triage.issueCount === 1 ? "issue" : "issues"})...`}</span>
          <span className="tr-acts">
            {link ? (
              <a className="ni-btn" data-quiet="" href={link} target="_blank" rel="noopener noreferrer">
                Open thread
              </a>
            ) : null}
            <button type="button" className="ni-btn" data-quiet="" aria-disabled={dim} onClick={() => run("dismiss", { all: true })}>
              Cancel
            </button>
          </span>
        </div>
        <p className="tr-sum">Read-only analysis in progress. Nothing is written to GitHub until you confirm.</p>
        {errLine}
      </section>
    );
  }

  if (triage.status !== "ready") {
    return (
      <section className="tr-box" data-err="" aria-label="DAG triage proposals">
        <div className="tr-head">
          <span className="tr-title">{`DAG triage ${triage.status || "failed"}`}</span>
          <span className="tr-acts">
            <button type="button" className="ni-btn" data-quiet="" aria-disabled={dim} onClick={() => run("dismiss", { all: true })}>
              Dismiss
            </button>
          </span>
        </div>
        <p className="tr-sum">{triage.error || "Triage did not produce reviewable proposals."}</p>
        {errLine}
      </section>
    );
  }

  return (
    <section className="tr-box" data-err={triageFailed(triage) || err || startErr ? "" : undefined} aria-label="DAG triage proposals">
      <div className="tr-head">
        <span className="tr-title">{triageTitle(triage)}</span>
        <span className="tr-acts">
          {triage.pending > 0 ? (
            <button type="button" className="ni-btn" data-go="" aria-disabled={dim} onClick={() => run("apply", { all: true })}>
              {`Confirm all (${triage.pending})`}
            </button>
          ) : null}
          <button type="button" className="ni-btn" data-quiet="" aria-disabled={dim} onClick={() => run("dismiss", { all: true })}>
            Dismiss
          </button>
        </span>
      </div>
      {triage.summary ? <p className="tr-sum">{triage.summary}</p> : null}
      {errLine}
      {!triage.changes.length ? (
        <p className="meta">No missing DAG links, tracks, or priorities proposed.</p>
      ) : (
        <>
          {triage.pending > 0 ? <p className="meta">Review each proposed change below. Nothing is written to GitHub until you confirm.</p> : null}
          <ul className="tr-list">
            {triage.changes.map((c) => (
              <li key={c.id} className="tr-row" data-change-id={c.id} data-kind={c.kind} data-status={c.status}>
                <Diff c={c} targetOf={targetOf} />
                {c.reason ? <span className="tr-reason">{c.reason}</span> : null}
                <span className="tr-row-acts">
                  {c.status === "pending" || c.status === "error" ? (
                    <>
                      {c.conflict ? (
                        <button type="button" className="ni-btn" data-act="replace" aria-disabled={dim} onClick={() => run("apply", { changeIds: [c.id], replaceParent: true })}>
                          Replace parent
                        </button>
                      ) : null}
                      <button type="button" className="ni-btn" data-act="apply" aria-disabled={dim} onClick={() => run("apply", { changeIds: [c.id] })}>
                        Confirm
                      </button>
                      <button type="button" className="ni-btn" data-quiet="" data-act="dismiss" aria-disabled={dim} onClick={() => run("dismiss", { changeIds: [c.id] })}>
                        Skip
                      </button>
                    </>
                  ) : c.status === "applied" ? (
                    <Mark state="done" word="applied" pill />
                  ) : c.status === "alreadySet" ? (
                    <Mark state="idle" word="already set" pill />
                  ) : c.status === "dismissed" ? (
                    <span className="tr-tag">skipped</span>
                  ) : null}
                </span>
                {c.error ? (
                  <span className="tr-err">
                    {(c.permission ? "[permission] " : c.conflict && c.existingParent ? `[conflict: parent ${edgeLabel(v, c.existingParent)}] ` : "") + c.error}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}
