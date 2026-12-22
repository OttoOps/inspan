import { Fragment, useLayoutEffect, useMemo, useRef, useState, type FocusEvent } from "react";
import type { RunAct } from "../api/board";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { RunChild } from "../api/generated/RunChild";
import type { RunEntry } from "../api/generated/RunEntry";
import type { RunTicket } from "../api/generated/RunTicket";
import type { RunView } from "../api/generated/RunView";
import type { PaneSummary } from "../layout/registry";
import type { WaitSetting } from "../api/generated/WaitSetting";
import { useOptionalSettings } from "../settings/SettingsProvider";
import { useBoard, useBoardStore, useFlowRead } from "../store/react";
import { AskLink, askWord, useAskJump } from "./AskLink";
import { ErrStrip, focusSetting, Segs } from "./FlowQueue";
import { activeEl, type Back } from "./focusBack";
import { Mark, type MarkState } from "./Mark";
import { usePaneMemory } from "./memory";
import { ThreadLink } from "./NeedsYou";
import { runStarts } from "./queueLead";
import { refKey } from "./needs";
import { cancelSays, childWait, issueId, memberNote, memberWait, nodeById, RUN_BAR, RUN_MEMBER, RUN_STATE, RUNS_OPEN_KEY, SETTING_NAME, runCounts, runLeft, runName, runNames, runConflicted, runDecision, runPrompt, runOpen, runStuck, sortRuns, watcherAsks, type MemberWait, type MemberWaitKind, type WaitPart } from "./queue";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const NO_RUNS: readonly RunView[] = [];
const NO_FOLDS: readonly string[] = [];
const NO_STARTS: readonly FlowIssue[] = [];
const NO_CARDS: readonly PlacedCard[] = [];

const WAIT_WORD: Record<MemberWaitKind, string> = { person: "Needs you", dependency: "Held", slot: "Slot", paused: "Paused", stalled: "Stalled" };
const WAIT_MARK: Partial<Record<MemberWaitKind, readonly [MarkState, string]>> = { person: ["need", "needs you"], paused: ["pause", "paused"] };
const TICKET_MARK: Record<string, readonly [MarkState, string]> = {
  running: ["run", "running"],
  waiting: ["wait", "waiting"],
  idle: ["idle", "idle"],
  paused: ["pause", "paused"],
  launching: ["launch", "launching"],
  failed: ["fail", "failed"],
  gone: ["idle", "gone"],
};

type Jump = (card: PlacedCard, from: HTMLElement | null) => void;

type OpenSetting = ((key: WaitSetting, from: HTMLElement) => void) | null;

interface WaitActs {
  jump: Jump;
  onResume: () => void;
  setting: OpenSetting;
}

function WaitBit({ p, m, said, acts: { jump, onResume, setting } }: { p: WaitPart; m: Pick<RunEntry, "label">; said: string; acts: WaitActs }) {
  if (typeof p === "string") return <>{p}</>;
  if ("card" in p) return <AskLink card={p.card} target={m.label} text={`View ${askWord(p.card)} ${p.card.id}`} className="run-ask" jump={jump} />;
  if ("issue" in p) return <Segs segs={[{ ref: p.issue, home: null }]} />;
  if ("pr" in p) return <Segs segs={[{ pr: p.pr, home: p.home }]} />;
  if ("setting" in p) {
    const name = `the ${SETTING_NAME[p.setting]} setting`;
    return setting ? (
      <button type="button" className="linkish run-go" data-setting={p.setting} aria-label={`Open the ${SETTING_NAME[p.setting]} setting, ${p.setting}`} onClick={(e) => setting(p.setting, e.currentTarget)}>
        {name}
      </button>
    ) : (
      <>{`${name} (${p.setting})`}</>
    );
  }
  if ("ticket" in p) {
    return p.link ? (
      <ThreadLink href={p.link} label={`Open the ticket for ${p.ticket}`} className="run-tk">
        {p.ticket}
      </ThreadLink>
    ) : (
      <>{p.ticket}</>
    );
  }
  return (
    <button type="button" className="linkish run-go" data-act="go-resume" aria-label={`Go to Resume for ${said}`} onClick={onResume}>
      resume
    </button>
  );
}

function WaitLine({ w, m, said, acts }: { w: MemberWait; m: Pick<RunEntry, "label">; said: string; acts: WaitActs }) {
  return (
    <span className="run-wait" data-wait={w.kind}>
      <span className="run-k">{WAIT_WORD[w.kind]}</span>{" "}
      {w.parts.map((p, i) => (
        <Fragment key={i}>
          <WaitBit p={p} m={m} said={said} acts={acts} />
        </Fragment>
      ))}
    </span>
  );
}

interface Retry {
  id: string;
  n: number;
}
const NO_RETRY: readonly Retry[] = [];

interface RunErr {
  run: string;
  act: string;
  kind: "cleanup" | "fail";
  text: string;
  stuck?: readonly Stuck[];
}

interface Stuck {
  issue: string;
  why: string | null;
}

const whyOf = (stuck: readonly Stuck[]) => {
  const first = stuck.find((x) => x.why);
  if (!first) return "";
  return stuck.every((x) => !x.why || x.why === first.why) ? `: ${first.why}` : `. ${first.issue}: ${first.why}`;
};
const listOf = (issues: readonly string[]) => (issues.length > 3 ? `${issues.slice(0, 3).join(", ")} and ${issues.length - 3} more` : issues.join(", "));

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
  issue?: string | undefined;
  ask?: string | undefined;
}

function JiraLink({ href, text, label }: { href: string; text: string; label: string }) {
  return (
    <a className="run-jira" href={href} target="_blank" rel="noopener noreferrer" aria-label={label}>
      {text}
    </a>
  );
}

function RunTitle({ r, v, full }: { r: RunView; v: FlowView | null; full: boolean }) {
  const t = r.target;
  if (t.kind === "lane") return <span className="run-t">{`Lane ${t.lane}`}</span>;
  if (t.kind === "map") {
    const key = full ? `${t.key} on ${t.site}` : t.key;
    return (
      <span className="run-t">
        {"Jira map "}
        <span className="fq-l">{r.map ? <JiraLink href={r.map.url} text={key} label={`Open ${t.key} in Jira`} /> : key}</span>
        {r.map?.title ? ` ${r.map.title}` : null}
      </span>
    );
  }
  const n = nodeById(v, t.epic);
  return (
    <span className="run-t">
      {"Epic "}
      <span className="fq-l">{n ? <Segs segs={[{ ref: full ? { ...n, label: t.epic } : n, home: null }]} /> : t.epic}</span>
      {n?.title ? ` ${n.title}` : null}
    </span>
  );
}

function TicketLink({ t, of }: { t: RunTicket; of: string }) {
  const [mk, word] = TICKET_MARK[t.status] ?? (["idle", t.status] as const);
  return (
    <span className="run-ticket" data-status={t.status}>
      {t.link ? (
        <ThreadLink href={t.link} label={`Open the ticket for ${of}`} className="run-tk">
          {t.label}
        </ThreadLink>
      ) : (
        t.label
      )}{" "}
      <Mark state={mk} word={word} />
    </span>
  );
}

function Watchers({ r, said, cards, jump }: { r: RunView; said: string; cards: readonly PlacedCard[]; jump: Jump }) {
  const ws = r.map?.watchers ?? [];
  if (!ws.length) return null;
  const key = r.target.kind === "map" ? r.target.key : "";
  return (
    <p className="run-watch" data-part="watcher">
      <span className="run-k">Watcher</span>{" "}
      {ws.map((w, i) => {
        const asks = runOpen(r) ? watcherAsks(w, cards) : [];
        return (
          <Fragment key={`${w.label}-${i}`}>
            {i ? ", " : null}
            <TicketLink t={w} of={key} />
            {asks.length ? (
              <>
                {" waits on you: "}
                {asks.map((card, n) => (
                  <Fragment key={card.id}>
                    {n ? " and " : null}
                    <AskLink card={card} target={w.label} text={`View ${askWord(card)} ${card.id}`} className="run-ask" jump={jump} />
                  </Fragment>
                ))}
              </>
            ) : null}
          </Fragment>
        );
      })}
      <span className="sr">{` for ${said}`}</span>
    </p>
  );
}

function ChildRow({ r, c, said, cards, acts }: { r: RunView; c: RunChild; said: string; cards: readonly PlacedCard[]; acts: WaitActs }) {
  const w = childWait(r, c, cards);
  const [mm, mw] = (w && WAIT_MARK[w.kind]) ?? RUN_MEMBER[c.status] ?? (["idle", String(c.status)] as const);
  return (
    <li data-issue={`${c.site}/${c.key}`} data-status={c.status} data-reason={c.reason} data-wait={w?.kind}>
      <Mark state={mm} word={mw} pill />
      <span className="ttl">
        <span className="fq-l">
          <JiraLink href={c.url} text={c.key} label={`Open ${c.key} in Jira`} />
        </span>{" "}
        {c.title}
      </span>
      {c.ticket ? <TicketLink t={c.ticket} of={c.key} /> : null}
      {w ? <WaitLine w={w} m={{ label: c.key }} said={said} acts={acts} /> : <span className="why">{c.why}</span>}
    </li>
  );
}

function RunRow({
  r,
  v,
  name,
  launch,
  starts,
  shared,
  busy,
  confirming,
  shown,
  retry,
  fresh,
  cards,
  jump,
  setting,
  onAct,
  onConfirm,
  onFold,
  onResume,
}: {
  r: RunView;
  v: FlowView | null;
  name: string;
  launch: string | null;
  starts: readonly FlowIssue[];
  shared: boolean;
  busy: boolean;
  confirming: boolean;
  shown: boolean;
  retry: boolean;
  fresh: boolean;
  cards: readonly PlacedCard[];
  jump: Jump;
  setting: OpenSetting;
  onAct: (act: RunAct) => void;
  onConfirm: (on: boolean) => void;
  onFold: () => void;
  onResume: () => void;
}) {
  const [mk, word] = RUN_STATE[r.state] ?? (["idle", String(r.state)] as const);
  const p = r.progress;
  const open = runOpen(r);
  const said = `flow run ${r.id} for ${name}`;
  const memId = `run-mem-${r.id}`;
  const cue = open ? runPrompt(r, launch, starts, shared, runConflicted(r, v, fresh)) : null;
  const decision = cue?.need && !shown ? runDecision(r, { v, cards, live: fresh }) : null;
  const left = runLeft(r);
  const what = r.map ? "children" : "issues";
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
        <RunTitle r={r} v={v} full={name !== runName(r.target, v)} />
        <span className="meta num">{`${r.id} · ${r.slots} slot${r.slots === 1 ? "" : "s"}`}</span>
      </div>
      <div className="run-progress">
        <div className="run-bar" role="img" aria-label={runCounts(p)}>
          {p.total
            ? RUN_BAR.filter((k) => p[k]).map((k) => <span key={k} className={`b-${k}`} style={{ width: `${((p[k] / p.total) * 100).toFixed(1)}%` }} />)
            : null}
        </div>
        <p className="meta num" aria-hidden="true">
          {runCounts(p)
            .replace(" of ", "/")
            .split(" · ")
            .map((part, k) => (
              <span key={k} className={k && part.startsWith("0 ") ? "sr" : undefined}>
                {k ? " · " : null}
                {part}
              </span>
            ))}
        </p>
      </div>
      {cue?.need ? (
        <p className="run-need" data-part="need">
          <Mark state="need" word={decision ? "Reply due" : "Needs you"} pill />
          {decision ? <AskLink {...decision} jump={jump} text={`View ${askWord(decision.card)} for ${decision.target}`} /> : cue.need}
        </p>
      ) : null}
      {cue?.next ? (
        <p className="run-next" data-part="next">
          <span className="run-k">Next</span> {cue.next}
        </p>
      ) : null}
      <Watchers r={r} said={said} cards={cards} jump={jump} />
      {left.length ? (
        <p className="run-need" data-part="cleanup">
          <Mark state="need" word="cleanup" pill /> {`The opt-in label is still on ${listOf(left)}, so ${left.length === 1 ? "it stays" : "they stay"} out of the picks.`}
        </p>
      ) : null}
      <div className="run-acts" role="group" aria-label={`Actions for ${said}`}>
        {r.state === "active" ? btn("pause", "Pause", `Pause ${said}`, () => onAct("pause")) : null}
        {r.state === "paused" ? btn("resume", "Resume", `Resume ${said}`, () => onAct("resume")) : null}
        {!open && (retry || left.length) ? btn("cancel", "Retry label removal", `Retry removing the opt-in label for ${said}`, () => onAct("cancel")) : null}
        <button type="button" className="ni-btn" data-quiet="" data-act="members" aria-expanded={shown} aria-controls={memId} aria-label={`${shown ? "Hide" : "Show"} the ${what} of ${said}`} onClick={onFold}>
          {shown ? `Hide ${what}` : `Show ${what}`}
        </button>
        {open && !confirming ? btn("cancel", "Cancel…", `Cancel ${said}`, () => onConfirm(true), true) : null}
      </div>
      {confirming ? (
        <div className="run-confirm" role="group" aria-label={`Cancel ${said}?`}>
          <p>{cancelSays(r)}</p>
          {btn("cancel-yes", "Cancel run", `Cancel ${said}`, () => onAct("cancel"), false, "stop")}
          {btn("cancel-no", "Keep run", `Keep ${said}`, () => onConfirm(false), true)}
        </div>
      ) : null}
      {shown && r.map ? (
        <ul className="run-mem" id={memId} aria-label={`Children of ${said}`}>
          {r.map.children.map((c) => (
            <ChildRow key={`${c.site}/${c.key}`} r={r} c={c} said={said} cards={cards} acts={{ jump, onResume, setting }} />
          ))}
        </ul>
      ) : shown ? (
        <ul className="run-mem" id={memId} aria-label={`Issues of ${said}`}>
          {r.members.map((m) => {
            const w = memberWait(r, m, { v, cards, live: fresh });
            const why = w ? null : (memberNote(r, m, v, fresh) ?? m.why);
            const [mm, mw] = (w && WAIT_MARK[w.kind]) ?? RUN_MEMBER[m.status] ?? (["idle", String(m.status)] as const);
            return (
              <li key={m.id} data-issue={m.id} data-status={m.status} data-wait={w?.kind}>
                <Mark state={mm} word={mw} pill />
                <span className="ttl">
                  <span className="fq-l">
                    <Segs segs={[{ ref: m, home: null }]} />
                  </span>{" "}
                  {m.title}
                </span>
                {w ? <WaitLine w={w} m={m} said={said} acts={{ jump, onResume, setting }} /> : why ? <span className="why">{why}</span> : null}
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
  const board = useBoard((s) => s.board);
  const cards = board?.cards ?? NO_CARDS;
  const read = useFlowRead();
  const settings = useOptionalSettings();
  const show = settings && settings.access !== "models" ? settings.show : null;
  const setting = useMemo<OpenSetting>(
    () =>
      show
        ? (key, from) => {
            show(null, from, "flow");
            focusSetting(key);
          }
        : null,
    [show],
  );
  const seen = useBoard((s) => s.flowSeen);
  const [folds, setFolds] = usePaneMemory<readonly string[]>(RUNS_OPEN_KEY, NO_FOLDS);
  const [history, setHistory] = usePaneMemory("runs:history", false);
  const [sel, setSel] = usePaneMemory<Focus | null>("runs:sel", null);
  const [was, setWas] = usePaneMemory<readonly string[] | null>("runs:was", null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [busy, setBusy] = useState<readonly string[]>([]);
  const [retry, setRetry] = usePaneMemory<readonly Retry[]>("runs:retry", NO_RETRY);
  const [err, setErr] = usePaneMemory<RunErr | null>("runs:error", null);
  const [said, setSaid] = useState("");
  const jump = useAskJump(setSaid);
  const box = useRef<HTMLDivElement>(null);
  const want = useRef<Focus | null>(null);
  const held = useRef<HTMLElement | null>(null);
  const mounted = useRef(false);
  const landing = useRef(0);
  const from = useRef(new Map<string, HTMLElement | null>());
  const rowOf = (id: string) => box.current?.querySelector<HTMLElement>(`[data-run="${CSS.escape(id)}"]`);
  const ctl = (f: Focus) => {
    const row = rowOf(f.run);
    const at = f.issue ? row?.querySelector<HTMLElement>(`[data-issue="${CSS.escape(f.issue)}"]`) : null;
    const issue = (f.ask ? at?.querySelector<HTMLElement>(`[data-ask="${CSS.escape(f.ask)}"]`) : null) ?? at?.querySelector<HTMLElement>(":is(a, button)");
    const direct = f.ask && !f.issue ? row?.querySelector<HTMLElement>(`.run-need [data-ask="${CSS.escape(f.ask)}"]`) : null;
    const title = f.act === "title" ? row?.querySelector<HTMLElement>(".run-t a") : null;
    return issue ?? direct ?? title ?? row?.querySelector<HTMLElement>(`[data-act="${f.act}"]`) ?? row?.querySelector<HTMLElement>('[data-act="members"]');
  };
  const errBack: Back = () => {
    const at = err ? { run: err.run, act: err.act } : null;
    return [at ? from.current.get(at.run) : null, at ? ctl(at) : null, box.current?.querySelector<HTMLElement>("[data-act]")];
  };
  const sorted = useMemo(() => sortRuns(runs), [runs]);
  const names = useMemo(() => runNames(runs, v), [runs, v]);
  const starts = useMemo(() => (v ? runStarts(v) : new Map<string, FlowIssue[]>()), [v]);
  const open = sorted.filter(runOpen);
  const done = sorted.filter((r) => !runOpen(r));
  const retrying = (id: string) => retry.some((x) => x.id === id);
  const pending = done.filter((r) => runLeft(r).length || retrying(r.id)).length;
  const live = confirm && open.some((r) => r.id === confirm) ? confirm : null;
  const nameOf = (r: RunView) => names.get(r.id) ?? r.id;
  const shared = useMemo(() => {
    const ids = new Set([...starts.values()].flat().map((i) => refKey(issueId(i))));
    return (v?.graph?.edges ?? []).some((e) => e.kind === "fileConflict" && ids.has(refKey(e.from)) && ids.has(refKey(e.to)));
  }, [starts, v]);
  const errRun = err ? sorted.find((r) => r.id === err.run) : undefined;
  const errLeft = err?.kind === "cleanup" && errRun && !retrying(errRun.id) && errRun.state === "cancelled" ? new Set((errRun.held ?? []).map(refKey)) : null;
  const errStuck = err?.stuck ? (errLeft ? err.stuck.filter((x) => errLeft.has(refKey(x.issue))) : err.stuck) : [];
  const errLine = err?.kind === "cleanup" ? `${err.text} ${listOf(errStuck.map((x) => x.issue))}${whyOf(errStuck)}. Those issues stay out of the picks until Retry label removal takes it off.` : (err?.text ?? "");
  const openHistoryFor = (id: string) => {
    const now = store.getState().flow.data?.runs?.find((x) => x.id === id);
    if (now && !runOpen(now)) setHistory(true);
  };

  useLayoutEffect(() => {
    const now = open.map((r) => r.id);
    if (was && was.length === now.length && was.every((id, k) => id === now[k])) return;
    setWas(now);
    if (!was) return;
    const moved = done.filter((r) => was.includes(r.id));
    const kept = moved.filter((r) => folds.includes(r.id) || sel?.run === r.id || err?.run === r.id || busy.includes(r.id));
    if (kept.length && !history) setHistory(true);
    const shown = kept[0];
    if (shown) setSaid(`Flow run ${shown.id} for ${nameOf(shown)} is ${shown.state} and moved to History.`);
  });

  useLayoutEffect(() => {
    if (retry.some((x) => x.n <= seen)) setRetry((xs) => xs.filter((x) => x.n > seen));
    if (err?.kind !== "cleanup" || retrying(err.run)) return;
    const run = sorted.find((r) => r.id === err.run);
    if (run?.state === "cancelled" && !runLeft(run).length) setErr(null);
  });

  useLayoutEffect(() => {
    const first = !mounted.current;
    mounted.current = true;
    const w = want.current;
    if (w) {
      want.current = null;
      ctl(w)?.focus({ preventScroll: true });
      return;
    }
    if (!sel || activeEl() || (held.current?.isConnected && !first)) return;
    if (!sorted.some((r) => r.id === sel.run)) {
      setSel(null);
      return;
    }
    if (landing.current) return;
    if (!first) {
      const b = ctl(sel);
      b?.focus({ preventScroll: true });
      b?.scrollIntoView?.({ block: "nearest" });
      return;
    }
    const at = sel;
    landing.current = requestAnimationFrame(() => {
      landing.current = requestAnimationFrame(() => {
        landing.current = 0;
        if (!activeEl()) ctl(at)?.focus({ preventScroll: true });
      });
    });
  });

  useLayoutEffect(
    () => () => {
      cancelAnimationFrame(landing.current);
      landing.current = 0;
      mounted.current = false;
    },
    [],
  );

  const onFocus = (e: FocusEvent<HTMLElement>) => {
    const el = e.target;
    const run = el.closest<HTMLElement>("[data-run]")?.dataset.run;
    held.current = run ? el : null;
    const issue = run ? el.closest<HTMLElement>("[data-issue]")?.dataset.issue : undefined;
    const ask = issue || el.closest(".run-need") ? el.dataset.ask : undefined;
    const at = run ? { run, act: el.dataset.act ?? (el.closest(".run-t") ? "title" : "members"), issue, ask } : null;
    if (at?.run !== sel?.run || at?.act !== sel?.act || at?.issue !== sel?.issue || at?.ask !== sel?.ask) setSel(at);
  };
  const onBlur = (e: FocusEvent<HTMLElement>) => {
    const to = e.relatedTarget instanceof Element ? e.relatedTarget : null;
    if (e.target.isConnected && to && !box.current?.contains(to) && to.closest("main")) {
      held.current = null;
      setSel(null);
    }
  };

  const act = (r: RunView, a: RunAct) => {
    if (busy.includes(r.id)) return;
    const name = `flow run ${r.id} for ${nameOf(r)}`;
    const owns = () => {
      const now = activeEl();
      return !now || !!now.closest(`[data-run="${CSS.escape(r.id)}"]`);
    };
    setBusy((b) => [...b, r.id]);
    setErr((e) => (e?.run === r.id ? null : e));
    from.current.set(r.id, activeEl());
    store
      .runAction(r.id, a)
      .then((res) => {
        if (a === "cancel") {
          setConfirm((c) => (c === r.id ? null : c));
          if (owns()) want.current = { run: r.id, act: "members" };
          const stuck = (res?.optOut ?? []).filter(runStuck);
          if (stuck.length) {
            const n = store.getState().flowAck;
            setRetry((x) => [...x.filter((y) => y.id !== r.id), { id: r.id, n }]);
            setErr({
              run: r.id,
              act: "members",
              kind: "cleanup",
              text: `Cancelled ${name}, but the opt-in label is still on`,
              stuck: stuck.map((o) => ({ issue: o.issue, why: o.error ?? null })),
            });
            openHistoryFor(r.id);
          } else setRetry((x) => x.filter((y) => y.id !== r.id));
        }
        setSaid(`${DONE_WORD[a]} ${name}.${DONE_SAID[a] ? ` ${DONE_SAID[a]}` : ""}`);
      })
      .catch((e: unknown) => {
        setErr({ run: r.id, act: a, kind: "fail", text: `Could not ${a} ${name}: ${errText(e)}` });
        openHistoryFor(r.id);
      })
      .finally(() => setBusy((b) => b.filter((id) => id !== r.id)));
  };

  const row = (r: RunView) => (
    <RunRow
      key={r.id}
      r={r}
      v={v}
      name={nameOf(r)}
      launch={v?.launch ?? null}
      starts={starts.get(r.id) ?? NO_STARTS}
      shared={shared}
      busy={busy.includes(r.id)}
      confirming={live === r.id}
      shown={folds.includes(r.id)}
      retry={retrying(r.id)}
      fresh={read.live}
      cards={cards}
      jump={jump}
      setting={setting}
      onAct={(a) => act(r, a)}
      onConfirm={(on) => {
        setConfirm(on ? r.id : null);
        want.current = { run: r.id, act: on ? "cancel-no" : "cancel" };
      }}
      onFold={() => {
        setFolds((f) => (f.includes(r.id) ? f.filter((id) => id !== r.id) : [...f, r.id]));
        want.current = { run: r.id, act: "members" };
      }}
      onResume={() => {
        const b = rowOf(r.id)?.querySelector<HTMLElement>('[data-act="resume"]');
        b?.focus();
        b?.scrollIntoView?.({ block: "nearest" });
      }}
    />
  );

  const histWord = `${done.length} finished${pending ? `, ${pending} with label cleanup pending` : ""}`;

  return (
    <div className="runs-pane" ref={box} onFocus={onFocus} onBlur={onBlur}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {err ? <ErrStrip text={errLine} back={errBack} onClose={() => setErr(null)} /> : null}
      <section className="fq-col runs-sec" data-part="open" aria-labelledby="runs-open-h">
        <h3 className="sr" id="runs-open-h">
          <Mark state="run" word="Open runs" />
          <span className="fq-hn num">{open.length}</span>
        </h3>
        {open.length ? (
          <ul className="runs-list" aria-label="Open flow runs">
            {open.map(row)}
          </ul>
        ) : (
          <p className="meta fq-empty">No run is open.</p>
        )}
      </section>
      {done.length ? (
        <section className="fq-col runs-sec" data-part="history" aria-labelledby="runs-hist-h">
          <h3 className="runs-hh" id="runs-hist-h">
            <button
              type="button"
              className="fq-h fq-fold"
              data-act="history"
              aria-expanded={history}
              aria-controls="runs-history"
              onClick={() => setHistory((h) => !h)}
            >
              <svg className="fq-chev" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path d="M4 6l4 4 4-4" />
              </svg>
              <Mark state="idle" word="History" />
              <span className="fq-why meta">{histWord}</span>
            </button>
          </h3>
          {history ? (
            <ul className="runs-list" id="runs-history" aria-label="Finished flow runs">
              {done.map(row)}
            </ul>
          ) : null}
        </section>
      ) : null}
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
    return { count: null, text: [open ? `${open} open` : "", done ? `${done} finished` : ""].filter(Boolean).join(" · ") || "None", urgency: null };
  }, [runs]);
}
