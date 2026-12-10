import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import type { RunAsk, RunPreview } from "../api/board";
import type { RunEntry } from "../api/generated/RunEntry";
import type { RunIssue } from "../api/generated/RunIssue";
import type { RunTarget } from "../api/generated/RunTarget";
import { focusFirst } from "../panes/focusBack";
import { useInspector } from "../panes/inspect";
import { Mark, type MarkState } from "../panes/Mark";
import { safeUrl } from "../panes/needs";
import { nodeById, runName } from "../panes/queue";
import { useBoard, useBoardStore } from "../store/react";
import "../panes/newIssues.css";
import "../panes/queue.css";
import "./graph.css";

export const RUN_PREVIEW_MS = 300;

type Open = (target: RunTarget, from: HTMLElement | null) => void;

interface RunApi {
  open: Open;
  said: string;
}

const RunContext = createContext<RunApi>({ open: () => {}, said: "" });

export function useOpenRun(): Open {
  return useContext(RunContext).open;
}

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Limit {
  n: number;
  what: string;
}

function limitOf(total: number | null | undefined, active: number | null | undefined, flowTotal: number | null | undefined): Limit | null {
  const pos = (n: number | null | undefined) => (typeof n === "number" && n > 0 ? n : null);
  const t = pos(total) ?? pos(flowTotal);
  const a = pos(active);
  if (a !== null && (t === null || a < t)) return { n: a, what: "the board's execution slots" };
  return t === null ? null : { n: t, what: "the board's ticket cap" };
}

function slotsOf(raw: string, cap: number | null): number | null {
  const s = raw.trim();
  if (!/^\d+$/.test(s)) return null;
  const n = Number(s);
  return n >= 1 && (!cap || n <= cap) ? n : null;
}

const askOf = (t: RunTarget, slots: number): RunAsk => (t.kind === "lane" ? { lane: t.lane, slots } : { epic: t.epic, slots });

function runSum(p: RunPreview): string {
  const s = p.start.length;
  const w = p.wait.length;
  const o = p.optIn.length;
  return `Starts ${s} now and ${w} as ${w === 1 ? "it frees" : "they free"}.${o ? ` Opts in ${o} first.` : ""}`;
}

function Ref({ i }: { i: RunIssue }) {
  const u = safeUrl(i.url);
  return <span className="rd-tl">{u ? <a href={u} target="_blank" rel="noopener noreferrer">{i.label}</a> : i.label}</span>;
}

function Sec({ name, title, mark, note, list, why }: { name: string; title: string; mark: MarkState; note?: string; list: readonly (RunIssue | RunEntry)[]; why: boolean }) {
  const id = useId();
  return (
    <section className="rd-sec" data-part={name} aria-labelledby={id}>
      <h3 id={id}>
        <Mark state={mark} word={title} />
        <span className="rd-n num">{list.length}</span>
      </h3>
      {note ? <p className="rd-meta">{note}</p> : null}
      {list.length ? (
        <ul className="rd-list">
          {list.map((i) => (
            <li key={i.id} data-issue={i.id}>
              <Ref i={i} />
              <span className="rd-ttl">{i.title}</span>
              {why && "why" in i ? <span className="rd-why">{i.why}</span> : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="rd-none">None.</p>
      )}
    </section>
  );
}

interface Ask {
  target: RunTarget;
  from: HTMLElement | null;
  gen: number;
}

function RunDialog({ ask, onClose, onSaid }: { ask: Ask; onClose: () => void; onSaid: (s: string) => void }) {
  const store = useBoardStore();
  const board = useBoard((s) => s.board);
  const v = useBoard((s) => s.flow.data);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const head = useId();
  const sub = useId();
  const note = useId();
  const lim = limitOf(board?.maxTicketsTotal, board?.maxActiveWork, v?.maxTicketsTotal);
  const cap = lim?.n ?? null;
  const [raw, setRaw] = useState(() => String(Math.max(1, Math.min(v?.maxTickets || 1, cap || Infinity))));
  const [preview, setPreview] = useState<{ p: RunPreview; slots: number } | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [startErr, setStartErr] = useState("");
  const seq = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const live = useRef(true);
  const t = ask.target;
  const slots = slotsOf(raw, cap);

  const run = useCallback(
    (text: string) => {
      if (timer.current) clearTimeout(timer.current);
      timer.current = null;
      const mine = ++seq.current;
      const n = slotsOf(text, cap);
      if (n === null) {
        setPreview(null);
        setLoading(false);
        setErr(`Enter a whole number of run slots, from 1${lim ? ` to ${lim.n}, ${lim.what}` : " up"}.`);
        return;
      }
      setLoading(true);
      setErr("");
      setStartErr("");
      store.runPreview(askOf(t, n)).then(
        (p) => {
          if (mine !== seq.current || !live.current) return;
          setPreview({ p, slots: n });
          setLoading(false);
        },
        (e: unknown) => {
          if (mine !== seq.current || !live.current) return;
          setPreview(null);
          setLoading(false);
          setErr(`Could not preview the run: ${errText(e)}`);
        },
      );
    },
    [cap, lim, store, t],
  );

  useEffect(() => {
    const d = dialog.current;
    if (d && !d.open) {
      if (typeof d.showModal === "function") d.showModal();
      else d.setAttribute("open", "");
    }
    live.current = true;
    input.current?.focus();
    input.current?.select();
    run(raw);
    return () => {
      live.current = false;
      if (timer.current) clearTimeout(timer.current);
    };
  }, []);

  const capWas = useRef(cap);
  useEffect(() => {
    if (capWas.current === cap) return;
    capWas.current = cap;
    run(raw);
  }, [cap, raw, run]);

  const lane = t.kind === "lane";
  const node = t.kind === "epic" ? nodeById(v, t.epic) : null;
  const name = runName(t, v);
  const off = v?.launch === "off";
  const p = preview && !err ? preview.p : null;
  const empty = !!p && !p.start.length && !p.wait.length;
  const ready = !!p && !loading && !busy && preview?.slots === slots && !off && !empty;
  const msg = err || startErr || (busy ? "Starting the run..." : loading ? "Previewing..." : !p ? "" : off ? "flow.launch is off, so a run would launch nothing." : empty ? "Nothing here can run: every issue is skipped." : runSum(p));
  const bad = !!err || !!startErr || off || empty;

  const start = () => {
    if (!ready || !preview) return;
    setBusy(true);
    setStartErr("");
    store.runStart(askOf(t, preview.slots)).then(
      (r) => {
        const missed = (r?.optIn ?? []).filter((o) => o.status !== "added").length;
        onSaid(
          `Started flow run ${r?.run?.id ?? ""} for ${name} with ${(r?.run?.members ?? []).length} issues.${missed ? ` ${missed} could not be opted in and stay out of the run.` : ""}`,
        );
        if (live.current) onClose();
      },
      (e: unknown) => {
        if (!live.current) return onSaid(`Could not start the flow run for ${name}: ${errText(e)}`);
        setBusy(false);
        setStartErr(`Could not start the run: ${errText(e)}`);
      },
    );
  };

  return (
    <dialog
      ref={dialog}
      className="run-dlg"
      aria-labelledby={head}
      aria-describedby={sub}
      onClose={onClose}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="rd-head">
        <h2 id={head}>{lane ? `Launch lane ${t.lane}` : `Launch epic ${node ? node.label : t.epic}`}</h2>
        <p className="rd-meta" id={sub}>
          {`${node?.title ? `${node.title}. ` : ""}A flow run launches ${lane ? "this lane's issues" : "this epic's open sub-issues"} in dependency order: the ready ones now, and each of the rest once its blockers close and a run slot frees.`}
        </p>
      </div>
      <div className="rd-body">
        <div className="rd-slots">
          <label htmlFor={`${head}-slots`}>Run slots</label>
          <input
            ref={input}
            id={`${head}-slots`}
            type="number"
            min={1}
            max={cap ?? undefined}
            step={1}
            inputMode="numeric"
            aria-describedby={note}
            aria-invalid={err && slots === null ? true : undefined}
            value={raw}
            onChange={(e) => {
              const text = e.target.value;
              setRaw(text);
              if (timer.current) clearTimeout(timer.current);
              timer.current = setTimeout(() => run(text), RUN_PREVIEW_MS);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                run(raw);
              }
            }}
          />
          <span className="rd-meta" id={note}>
            {`How many of this run's tickets run at once. Defaults to flow.maxTickets, ${v?.maxTickets || 1}${lim ? `; at most ${lim.n}, ${lim.what}` : ""}.${p ? ` ${p.free} slot${p.free === 1 ? " is" : "s are"} free now.` : ""}`}
          </span>
        </div>
        {p ? (
          <>
            {p.optIn.length ? (
              <Sec name="optin" title="Opted in" mark="adv" note="Starting the run adds the flow's opt-in label to these issues. Cancelling the run takes it off again." list={p.optIn} why={false} />
            ) : null}
            <Sec name="start" title="Starts now" mark="launch" list={p.start} why={false} />
            <Sec name="wait" title="Waits" mark="wait" list={p.wait} why />
            <Sec name="skip" title="Skipped" mark="idle" list={p.skipped} why />
          </>
        ) : null}
      </div>
      <div className="rd-foot">
        <p className="rd-msg" role="status" aria-live="polite" data-bad={bad ? "" : undefined}>
          {msg}
        </p>
        <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
          Close
        </button>
        <button type="button" className="ni-btn" data-go="" aria-disabled={!ready || undefined} onClick={start}>
          Start run
        </button>
      </div>
    </dialog>
  );
}

export function RunProvider({ children }: { children: ReactNode }) {
  const [ask, setAsk] = useState<Ask | null>(null);
  const [said, setSaid] = useState("");
  const gen = useRef(0);
  const { close } = useInspector();
  const v = useBoard((s) => s.flow.data);
  const auth = useBoard((s) => s.auth);
  const enabled = !!v?.enabled;

  useEffect(() => {
    if (auth) setAsk(null);
  }, [auth]);

  const open = useCallback<Open>(
    (target, from) => {
      if (!enabled) {
        setSaid("A flow run needs the flow on: set flow.maxTickets in the config.");
        return;
      }
      close(false);
      const active = document.activeElement;
      setSaid("");
      setAsk({ target, from: from ?? (active instanceof HTMLElement && active !== document.body ? active : null), gen: ++gen.current });
    },
    [enabled, close],
  );

  const shut = useCallback(() => {
    setAsk((a) => {
      const back = a?.from;
      const epic = a?.target.kind === "epic" ? a.target.epic : null;
      requestAnimationFrame(() => {
        const node = epic ? [...document.querySelectorAll<HTMLElement>(".gnode")].find((b) => b.dataset.id === epic) : null;
        focusFirst(back, back?.parentElement?.closest<HTMLElement>("[tabindex]"), node);
      });
      return null;
    });
  }, []);

  const value = useMemo(() => ({ open, said }), [open, said]);
  return (
    <RunContext.Provider value={value}>
      {children}
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {ask && !auth ? <RunDialog key={ask.gen} ask={ask} onClose={shut} onSaid={setSaid} /> : null}
    </RunContext.Provider>
  );
}

