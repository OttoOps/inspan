import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { RunAct } from "../api/board";
import type { FlowView } from "../api/generated/FlowView";
import type { RunView } from "../api/generated/RunView";
import type { PaneSummary } from "../layout/registry";
import { useBoard, useBoardStore } from "../store/react";
import { ErrStrip, Segs } from "./FlowQueue";
import { activeEl, type Back } from "./focusBack";
import { Mark } from "./Mark";
import { usePaneMemory } from "./memory";
import { nodeById, RUN_BAR, RUN_MEMBER, RUN_STATE, runCounts, runName, runOpen, runStuck, sortRuns } from "./queue";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const NO_RUNS: readonly RunView[] = [];
const NO_FOLDS: readonly string[] = [];

const DONE_SAID: Record<RunAct, string> = {
  pause: "It launches nothing until you resume it.",
  resume: "",
  cancel: "It launches nothing more, and its running tickets carry on.",
};
const DONE_WORD: Record<RunAct, string> = { pause: "Paused", resume: "Resumed", cancel: "Cancelled" };

function useRuns(): { v: FlowView | null; runs: readonly RunView[] } {
  const flowOn = useBoard((s) => s.board?.flow === true);
  const v = useBoard((s) => s.flow.data);
  const live = flowOn && v?.enabled ? v : null;
  return { v: live, runs: live?.runs ?? NO_RUNS };
}

interface Focus {
  run: string;
  act: string;
}

function RunTitle({ r, v }: { r: RunView; v: FlowView | null }) {
  const t = r.target;
  if (t.kind === "lane") return <span className="run-t">{`Lane ${t.lane}`}</span>;
  const n = nodeById(v, t.epic);
  return (
    <span className="run-t">
      {"Epic "}
      <span className="fq-l">{n ? <Segs segs={[{ ref: n, home: null }]} /> : t.epic}</span>
      {n?.title ? ` ${n.title}` : null}
    </span>
  );
}

function RunRow({
  r,
  v,
  busy,
  confirming,
  shown,
  retry,
  onAct,
  onConfirm,
  onFold,
}: {
  r: RunView;
  v: FlowView | null;
  busy: boolean;
  confirming: boolean;
  shown: boolean;
  retry: boolean;
  onAct: (act: RunAct) => void;
  onConfirm: (on: boolean) => void;
  onFold: () => void;
}) {
  const [mk, word] = RUN_STATE[r.state] ?? (["idle", String(r.state)] as const);
  const p = r.progress;
  const open = runOpen(r);
  const said = `flow run ${r.id} for ${runName(r.target, v)}`;
  const memId = `run-mem-${r.id}`;
  const btn = (act: string, text: string, label: string, run: () => void, quiet = false, tone?: string) => (
    <button
      type="button"
      className="ni-btn"
      data-act={act}
      data-quiet={quiet ? "" : undefined}
      data-tone={tone}
      aria-label={label}
      aria-disabled={busy || undefined}
      onClick={() => {
        if (!busy) run();
      }}
    >
      {text}
    </button>
  );
  return (
    <li className="run-row" data-run={r.id} data-state={r.state}>
      <div className="run-h">
        <Mark state={mk} word={word} pill />
        <RunTitle r={r} v={v} />
        <span className="meta num">{`${r.id} · ${r.slots} slot${r.slots === 1 ? "" : "s"}`}</span>
      </div>
      <div className="run-bar" role="img" aria-label={runCounts(p)}>
        {p.total
          ? RUN_BAR.filter((k) => p[k]).map((k) => <span key={k} className={`b-${k}`} style={{ width: `${((p[k] / p.total) * 100).toFixed(1)}%` }} />)
          : null}
      </div>
      <p className="meta num">{runCounts(p)}</p>
      <div className="run-acts" role="group" aria-label={`Actions for ${said}`}>
        {r.state === "active" ? btn("pause", "Pause", `Pause ${said}`, () => onAct("pause")) : null}
        {r.state === "paused" ? btn("resume", "Resume", `Resume ${said}`, () => onAct("resume")) : null}
        {open && !confirming ? btn("cancel", "Cancel…", `Cancel ${said}`, () => onConfirm(true), true) : null}
        {!open && retry ? btn("cancel", "Retry label removal", `Retry removing the opt-in label for ${said}`, () => onAct("cancel")) : null}
        <button type="button" className="ni-btn" data-quiet="" data-act="members" aria-expanded={shown} aria-controls={memId} aria-label={`${shown ? "Hide" : "Show"} the issues of ${said}`} onClick={onFold}>
          {shown ? "Hide issues" : "Show issues"}
        </button>
      </div>
      {confirming ? (
        <div className="run-confirm" role="group" aria-label={`Cancel ${said}?`}>
          <p>Cancelling stops further launches from this run. Tickets already running are left alone. The run takes its opt-in label back off the issues it added it to.</p>
          {btn("cancel-yes", "Cancel run", `Cancel ${said}`, () => onAct("cancel"), false, "stop")}
          {btn("cancel-no", "Keep run", `Keep ${said}`, () => onConfirm(false), true)}
        </div>
      ) : null}
      {shown ? (
        <ul className="run-mem" id={memId} aria-label={`Issues of ${said}`}>
          {r.members.map((m) => {
            const [mm, mw] = RUN_MEMBER[m.status] ?? (["idle", String(m.status)] as const);
            return (
              <li key={m.id} data-issue={m.id} data-status={m.status}>
                <Mark state={mm} word={mw} pill />
                <span className="ttl">
                  <span className="fq-l">
                    <Segs segs={[{ ref: m, home: null }]} />
                  </span>{" "}
                  {m.title}
                </span>
                {m.why ? <span className="why">{m.why}</span> : null}
              </li>
            );
          })}
        </ul>
      ) : null}
    </li>
  );
}

export function FlowRuns() {
  const { v, runs } = useRuns();
  const store = useBoardStore();
  const [folds, setFolds] = usePaneMemory<readonly string[]>("runs:open", NO_FOLDS);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [busy, setBusy] = useState<readonly string[]>([]);
  const [retry, setRetry] = usePaneMemory<readonly string[]>("runs:retry", NO_FOLDS);
  const [err, setErr] = usePaneMemory<string | null>("runs:error", null);
  const [said, setSaid] = useState("");
  const list = useRef<HTMLUListElement>(null);
  const want = useRef<Focus | null>(null);
  const from = useRef<HTMLElement | null>(null);
  const errRun = useRef("");
  const errBack: Back = () => {
    const row = list.current?.querySelector<HTMLElement>(`[data-run="${CSS.escape(errRun.current)}"]`);
    return [from.current, row?.querySelector<HTMLElement>('[data-act="members"]'), row?.querySelector<HTMLElement>("[data-act]"), list.current?.querySelector<HTMLElement>("[data-act]")];
  };
  const sorted = useMemo(() => sortRuns(runs), [runs]);
  const live = confirm && sorted.some((r) => r.id === confirm && runOpen(r)) ? confirm : null;

  useLayoutEffect(() => {
    const w = want.current;
    if (!w) return;
    want.current = null;
    const row = list.current?.querySelector<HTMLElement>(`[data-run="${CSS.escape(w.run)}"]`);
    const b = row?.querySelector<HTMLElement>(`[data-act="${w.act}"]`) ?? row?.querySelector<HTMLElement>("[data-act]");
    b?.focus({ preventScroll: true });
  });

  const act = (r: RunView, a: RunAct) => {
    if (busy.includes(r.id)) return;
    const name = `flow run ${r.id} for ${runName(r.target, v)}`;
    setBusy((b) => [...b, r.id]);
    setErr(null);
    from.current = activeEl();
    errRun.current = r.id;
    store
      .runAction(r.id, a)
      .then((res) => {
        if (a === "cancel") {
          setConfirm(null);
          want.current = { run: r.id, act: "members" };
          const stuck = (res?.optOut ?? []).filter(runStuck);
          if (stuck.length) {
            setRetry((x) => (x.includes(r.id) ? x : [...x, r.id]));
            setErr(
              `Cancelled ${name}, but the opt-in label is still on ${stuck.map((o) => o.issue).join(", ")}${stuck[0]?.error ? `: ${stuck[0].error}` : ""}. Those issues stay out of the picks until Retry label removal takes it off.`,
            );
          } else setRetry((x) => x.filter((id) => id !== r.id));
        }
        setSaid(`${DONE_WORD[a]} ${name}.${DONE_SAID[a] ? ` ${DONE_SAID[a]}` : ""}`);
      })
      .catch((e: unknown) => setErr(`Could not ${a} ${name}: ${errText(e)}`))
      .finally(() => setBusy((b) => b.filter((id) => id !== r.id)));
  };

  return (
    <div className="runs-pane">
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {err ? <ErrStrip text={err} back={errBack} onClose={() => setErr(null)} /> : null}
      <ul className="runs-list" ref={list} aria-label="Flow runs">
        {sorted.map((r) => (
          <RunRow
            key={r.id}
            r={r}
            v={v}
            busy={busy.includes(r.id)}
            confirming={live === r.id}
            shown={folds.includes(r.id)}
            retry={retry.includes(r.id)}
            onAct={(a) => act(r, a)}
            onConfirm={(on) => {
              setConfirm(on ? r.id : null);
              want.current = { run: r.id, act: on ? "cancel-no" : "cancel" };
            }}
            onFold={() => {
              setFolds((f) => (f.includes(r.id) ? f.filter((id) => id !== r.id) : [...f, r.id]));
              want.current = { run: r.id, act: "members" };
            }}
          />
        ))}
      </ul>
    </div>
  );
}

export function useRunsShown(): boolean {
  return useRuns().runs.length > 0;
}

export function useRunsSummary(): PaneSummary {
  const { runs } = useRuns();
  return useMemo(() => {
    const open = runs.filter(runOpen).length;
    const done = runs.length - open;
    return { count: open || null, text: [open ? `${open} open` : "", done ? `${done} finished` : ""].filter(Boolean).join(" · ") || "None", urgency: null };
  }, [runs]);
}
