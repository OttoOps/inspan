import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, type FocusEvent, type ReactNode } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter, useFilterController } from "../filter/FilterProvider";
import { onForge } from "../forge";
import { JumpCounts, Tick, type JumpCount, type LeadTone } from "../layout/Lead";
import { hmAt } from "../shell/time";
import { useBoard, useBoardStore, useFlowRead } from "../store/react";
import { activeTriage } from "../store/store";
import { useAskJump } from "./AskLink";
import { FLOW_OPEN, FLOW_OPEN_KEY, FLOW_OFF, focusSetting } from "./FlowQueue";
import { useOptionalSettings } from "../settings/SettingsProvider";
import { useInspector } from "./inspect";
import { Mark, type MarkState } from "./Mark";
import { usePaneMemory } from "./memory";
import { safeUrl } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import { usePlan } from "./PlanWork";
import { issueId, nodeOf } from "./queue";
import { holdLine, lastRead, LEAD_UNCONFIRMED, leadOf, splitLine, type Lead, type LeadKind } from "./queueLead";
import { CardGo } from "./RefChip";
import { PRESS_ONLY, useSteady } from "./steady";
import { useRevealRouting, useRoutingShown } from "./routingReveal";
import "./queue.css";
import { land } from "./land";
import { FOLDED_LINE, useQueueFold } from "./queueFold";
import { QueueMap } from "./QueueMap";

const MARK: Readonly<Record<LeadKind, readonly [MarkState, string]>> = {
  loading: ["idle", "Reading"],
  off: ["idle", "Flow off"],
  disabled: ["idle", "Flow off"],
  error: ["fail", "Unread"],
  next: ["pr-green", "Ready"],
  manual: ["idle", "Launch off"],
  paused: ["wait", "Paused"],
  held: ["wait", "Held"],
  nomatch: ["idle", "No match"],
  blocked: ["wait", "Waiting"],
  skipped: ["idle", "Skipped"],
  runs: ["run", "Runs open"],
  empty: ["idle", "Empty"],
};

const TONE: Readonly<Partial<Record<LeadKind, LeadTone>>> = {
  error: "blocked",
  next: "moving",
  paused: "stalled",
  held: "stalled",
  blocked: "blocked",
  runs: "moving",
};

const SHORT_QUEUE = 4;
const NO_CARDS: readonly PlacedCard[] = [];

function Outcome({ lead }: { lead: Lead }) {
  const { line, slots } = lead;
  if (slots && lead.next?.wait?.kind === "flowFull") {
    const end = `: ${slots.used} of ${slots.limit} flow slots are in use.`;
    if (line.startsWith("Ready. Waits until ") && line.endsWith(end)) return <span className="sr">{line}</span>;
  }
  return <>{line}</>;
}

export function QueueLead() {
  const board = useBoard((s) => s.board);
  const snap = useBoard((s) => s.flow);
  const read = useFlowRead();
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const filter = useBoardFilter();
  const ctl = useFilterController();
  const plan = usePlan();
  const settings = useOptionalSettings();
  const canSet = !!settings && settings.access !== "models";
  const online = useBoard(s => s.connection === "live");
  const goCard = useContext(CardGo);
  const { inspect } = useInspector();
  const targetOf = useNodeTarget();
  const revealRouting = useRevealRouting();
  const routing = useRoutingShown();
  const [, setOpen] = usePaneMemory(FLOW_OPEN_KEY, FLOW_OPEN);
  const say = useCallback((text: string) => ctl?.announce(text), [ctl]);
  const askJump = useAskJump(say);
  const box = useRef<HTMLElement>(null);
  const held = useRef<HTMLElement | null>(null);
  const fold = useQueueFold(box);
  const triage = useBoard((s) => !!activeTriage(s));
  const hadGraph = useRef(false);
  if (snap.data?.graph?.nodes.length) hadGraph.current = true;

  const flowOn = !!board?.flow;
  const fresh = flowOn ? snap.data : null;
  const cards = board?.cards;
  const at = read.syncedAt ? hmAt(read.syncedAt) : null;
  const computed = useMemo(
    () =>
      leadOf({
        read: !!board,
        flowOn,
        v: fresh,
        error: snap.error ? snap.error.message : null,
        at: at || null,
        refreshing: read.refreshing,
        filtering: filter.on,
        match: (i, phase) => filter.flowIssue(i, phase),
        count: filter.count,
      }),
    [board, flowOn, fresh, snap.error, at, read.refreshing, filter],
  );
  const pair = useMemo(() => ({ lead: computed, v: fresh }), [computed, fresh]);
  const shown = useSteady(pair);
  const now = useSteady(pair, PRESS_ONLY);
  const lead = lastRead(shown.lead, now.lead, cards ?? NO_CARDS);
  const v = lead === now.lead ? now.v : shown.v;
  const mapNow = useMemo(() => (computed.slots && fresh ? { v: fresh, slots: computed.slots } : null), [computed, fresh]);
  const map = useSteady(mapNow, PRESS_ONLY);

  useLayoutEffect(() => {
    const was = held.current;
    const bar = was?.closest(".ql-answer") ? box.current?.closest(".stack")?.querySelector(".fq-pane[data-folded-empty]") : null;
    if (!was || (was.isConnected && !bar)) return;
    held.current = null;
    const now = document.activeElement;
    if (now && now !== document.body && now !== was) return;
    const same = was.dataset.act === "routing" ? bar?.querySelector<HTMLElement>(".fq-folded-routing") : null;
    (same ?? box.current)?.focus({ preventScroll: true });
  });

  const onFocus = (e: FocusEvent<HTMLElement>) => {
    held.current = e.target instanceof HTMLElement && e.target !== box.current ? e.target : null;
  };
  const onBlur = (e: FocusEvent<HTMLElement>) => {
    if (e.target instanceof HTMLElement && e.target.isConnected) held.current = null;
  };

  const loading = !board || lead.kind === "loading";
  const next = lead.next;
  const node = next && v ? nodeOf(v, next) : null;
  const gh = next ? safeUrl(next.url) : null;
  const [mark, word] = MARK[lead.kind];

  const confirmed = lead.kind === "next" && !lead.stale && !lead.line.startsWith(LEAD_UNCONFIRMED);
  const acts: ReactNode[] = [];
  if (lead.card && goCard) {
    const id = lead.card;
    acts.push(
      <button
        key={`card:${id}`}
        type="button"
        className="ni-btn"
        data-act="card"
        data-ask={id}
        aria-label={`Answer in Needs you: launch card ${id}`}
        onClick={(e) => {
          const card = cards?.find((c) => c.id === id);
          if (card) askJump(card, e.currentTarget);
          else goCard(id);
        }}
      >
        Answer in Needs you
      </button>,
    );
  }
  if (lead.kind === "nomatch" && ctl) {
    acts.push(
      <button
        key="clear"
        type="button"
        className="ni-btn"
        data-quiet=""
        data-act="clear"
        onClick={() => {
          ctl.pick("", true);
          ctl.announce("Every filter cleared.");
        }}
      >
        Clear filters
      </button>,
    );
  }
  if (lead.kind === "blocked" && lead.bottleneck) {
    const b = lead.bottleneck;
    const why = lead.blockers && lead.blockers > 1 ? `1 of ${lead.blockers} blockers for ${lead.holds}` : lead.holds ? `holds up ${lead.holds}` : "";
    const says = why ? `${b.label} ${why}` : "";
    acts.push(
      <button key={`neck:${b.id}`} type="button" className="ni-btn" data-go="" data-act="bottleneck" aria-label={`${says ? `${says}. ` : ""}Top bottleneck ${b.label}: inspect it`} onClick={(e) => inspect(targetOf(b), e.currentTarget)}>
        {why ? `Inspect ${b.label} · ${why}` : `Inspect ${b.label}`}
      </button>,
    );
  }
  if (lead.kind === "skipped") {
    acts.push(
      <button
        key="skipped"
        type="button"
        className="ni-btn"
        data-quiet=""
        data-act="skipped"
        onClick={() => {
          setOpen((o) => ({ ...o, skipped: true }));
          land('[data-pane="flow"] .fq-col[data-col="skipped"] .fq-fold');
        }}
      >
        Show skipped
      </button>,
    );
  }
  if (lead.kind === "error" || lead.stale) {
    acts.push(
      <button key="retry" type="button" className="ni-btn" data-quiet="" data-act="retry" aria-busy={snap.loading || undefined} onClick={() => void store.refreshFlow({ force: true })}>
        Retry
      </button>,
    );
  }

  const waiting = lead.waiting;
  const goWaiting = waiting
    ? () => {
        setOpen((o) => ({ ...o, blocked: true }));
        land('[data-pane="flow"] .fq-col[data-col="blocked"] .fq-fold');
      }
    : null;
  const goRuns = lead.runs ? () => land("#pane-runs-title") : null;
  const runWord = lead.openRuns === 1 ? "open run" : "open runs";
  const manual = lead.kind === "off" || lead.kind === "disabled";
  const counts: JumpCount[] = [
    {
      key: "ready",
      count: lead.readyShown,
      icon: "queue",
      word: "ready",
      label: `${lead.readyShown} ready, go to the Ready queue`,
      tone: lead.ready ? "moving" : "waiting",
      go: lead.ready ? () => land("#fq-ready-h") : null,
    },
    {
      key: "waiting",
      count: waiting === null ? null : lead.waitingShown,
      icon: "graph",
      word: "waiting",
      tail: "on other work",
      label: `${lead.waitingShown} waiting on other work, go to the list`,
      tone: "waiting",
      go: goWaiting,
    },
    {
      key: "runs",
      count: lead.openRuns,
      icon: "runs",
      word: runWord,
      label: `${lead.openRuns} ${runWord}, go to Flow runs`,
      tone: lead.openRuns ? "moving" : "waiting",
      go: goRuns,
    },
  ];
  const unreadEmpty = lead.kind === "error" && !!lead.stale;
  const virgin = lead.kind === "off" && !board?.tree?.length && !hadGraph.current && !!snap.data && !snap.error && !snap.data.stale && !snap.data.graph?.warnings?.length && !triage;
  const links = counts.filter((row) => row.go && !(next && row.key === "ready"));
  const jumps = fold.folded ? [] : unreadEmpty ? links.filter((row) => row.count) : filter.on || lead.stale || !(next || links.length) ? counts : links;
  const [head, gap, tail] = next || loading ? ["", "", ""] : splitLine(lead.line);
  const hold = lead.kind === "blocked" && v && !filter.on ? holdLine(v.blocked) : "";
  const full = confirmed && lead.next?.wait?.kind === "flowFull";
  const leadTone: LeadTone | undefined = lead.card ? "needs" : full ? "waiting" : TONE[lead.kind];
  const leadMark: MarkState = lead.card ? "need" : full ? "wait" : confirmed ? "pr-green" : mark;
  const leadWord = lead.card ? "Offered" : full ? "Waiting for slot" : confirmed ? "Up next" : word;
  const hasMap = !!map;
  const unread = !hasMap && (loading || lead.kind === "error" || !!lead.stale);
  const echoNow = hasMap && confirmed && !lead.card && !filter.on && !!next && !!v?.queue[0] && issueId(next) === issueId(v.queue[0]);
  const echo = useSteady(echoNow) && echoNow;
  const planning = plan ? (
    <button type="button" className="ni-btn ql-plan-btn" data-go={acts.length ? undefined : ""} data-quiet={acts.length ? "" : undefined} data-act="plan" aria-label={manual ? "Plan a manual launch" : "Plan work: queue or launch issues, or run an epic or lane"} onClick={(e) => plan.show(e.currentTarget)}>
      {manual ? "Plan a manual launch" : "Plan work"}
    </button>
  ) : null;
  const openLaunch = online && settings?.access === "full" ? (from: HTMLButtonElement) => {
    settings.show(null, from, "flow");
    focusSetting("flow.launch");
  } : null;
  const enableFlow =
    lead.kind === "off" && canSet && settings?.show ? (
      <button
        type="button"
        className="ni-btn"
        data-quiet=""
        data-setting="flow.maxTickets"
        onClick={(e) => {
          settings.show(null, e.currentTarget, "flow");
          focusSetting("flow.maxTickets");
        }}
      >
        Set the flow ticket limit
      </button>
    ) : null;

  return (
    <section
      ref={box}
      className="ql"
      data-lead=""
      data-ask-home="flow"
      data-map={unread || hasMap ? "" : undefined}
      data-empty-queue={fold.folded ? "" : undefined}
      data-virgin={virgin ? "" : undefined}
      data-full={full ? "" : undefined}
      data-kind={lead.kind}
      data-read={read.kind}
      data-refreshing={read.refreshing ? "" : undefined}
      aria-label={fold.folded ? "Flow slots" : undefined}
      aria-labelledby={fold.folded ? undefined : "ql-h"}
      aria-describedby={fold.folded ? FOLDED_LINE : "ql-line"}
      aria-busy={loading || undefined}
      tabIndex={-1}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      {hasMap || unread ? <QueueMap read={map} loading={loading} full={full} openLaunch={openLaunch} actions={planning} /> : null}
      <div className="ql-answer" data-echo={!echo ? undefined : v && v.queue.length <= SHORT_QUEUE ? "short" : ""}>
        <div className={echo ? "ql-main sr" : "ql-main"} data-state={leadTone}>
          <h2 className={`ql-h${next ? "" : " sr"}`} id="ql-h">
            {next ? <Mark state={leadMark} word={leadWord} /> : <span className="ql-k">Up next</span>}
            {!next || word !== leadWord ? <span className="sr"><Mark state={mark} word={word} pill /></span> : null}
          </h2>
          {next ? (
            <p key={issueId(next)} className="ql-item" data-key={issueId(next)}>
              <span className="fq-l">
                {gh && !echo ? (
                  <a href={gh} target="_blank" rel="noopener noreferrer" aria-label={`Open issue ${next.label} ${onForge(gh)}`}>
                    {next.label}
                  </a>
                ) : (
                  next.label
                )}
              </span>
              {node && !echo ? (
                <button type="button" className="ql-t lead-h" title={next.title} aria-label={`Inspect ${next.label}: ${next.title}`} onClick={(e) => inspect(targetOf(node), e.currentTarget)}>
                  {next.title}
                </button>
              ) : (
                <span className="ql-t lead-h" title={next.title}>
                  {next.title}
                </span>
              )}
            </p>
          ) : loading ? (
            <p className="ql-item ql-ph" aria-hidden="true">
              <span className="ql-ph-l" />
              <span className="ql-ph-t lead-h" />
            </p>
          ) : null}
          {head ? (
            <p className="ql-line ql-say" id="ql-line" data-part="outcome">
              <strong className="lead-h">
                <Tick n={head} />
              </strong>
              {tail ? (
                <>
                  <span className="sr">{gap}</span>
                  <span className={lead.kind === "blocked" ? "sr" : "ql-tail"}>{tail}</span>
                </>
              ) : lead.kind === "off" ? (
                <span className="ql-tail">
                  {virgin ? "No open tickets or dependencies yet. " : null}
                  {canSet ? "Tickets start by hand. With a flow ticket limit, ready issues queue for free slots." : FLOW_OFF}
                </span>
              ) : null}
            </p>
          ) : (
            <p className="ql-line" id="ql-line" data-part="outcome">
              <Outcome lead={lead} />
            </p>
          )}
          {hold ? (
            <p className="ql-hold" data-part="hold">
              {hold}
            </p>
          ) : null}
          {lead.stale ? (
            <p className="ql-meta meta" data-part="stale">
              {lead.stale}
            </p>
          ) : null}
          {lead.fresh ? (
            <p className="ql-meta meta sr" data-part="fresh">
              {lead.fresh}
            </p>
          ) : null}
        </div>
        <div className="ql-plan">
          {acts}
          {hasMap || unread ? null : planning}
          {enableFlow}
          <span className="ql-more">
            <button type="button" className="ni-btn" data-quiet="" data-act="graph" aria-label="Dependencies: go to the Dependency graph" onClick={() => land("#pane-graph-title")}>
              Dependencies
            </button>
            {routing ? (
              <button type="button" className="ni-btn" data-quiet="" data-act="routing" aria-label="Routing: go to Launch routing" onClick={revealRouting}>
                Routing
              </button>
            ) : null}
          </span>
        </div>
        {manual || !jumps.length ? null : <JumpCounts className="ql-stats" itemClass="ql-stat" label="Queue counts" rows={jumps} />}
      </div>
    </section>
  );
}
