import { cloneElement, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ComponentProps, type KeyboardEvent, type ReactElement, type ReactNode } from "react";
import { cardKey, launchAgainFailed, type IssueLaunchConfirm, type IssueStep } from "../api/board";
import type { GraphNode } from "../api/generated/GraphNode";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { SplitPlan } from "../api/generated/SplitPlan";
import { changeNum, changeRef, forgeLabel, forgeTag, GITHUB, isForgeUrl, onForge } from "../forge";
import { useBoardFilter } from "../filter/FilterProvider";
import { useNeedsTally } from "../filter/useNeedsYouCount";
import { canShowModal, useOpenFull } from "../panes/FullMessage";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { sameTarget, useInspector, type InspectTarget } from "../panes/inspect";
import { pendingActs, WORDS } from "../panes/issues";
import { ticketStage } from "../panes/journey";
import { Journey } from "../panes/Journey";
import { Mark, type MarkState } from "../panes/Mark";
import { Markdown } from "../panes/Markdown";
import { RefTime } from "../panes/RefChip";
import { useAttention, wakeAt } from "../panes/attention";
import { SplitSummary } from "../panes/SplitSummary";
import { mdBlocks } from "../panes/markdown";
import { actKey, coverOf, coverPr, coversOf, DONE_WORD, newLabels, statusOf } from "../panes/newIssues";
import { CoverBadge, RouteAct } from "../panes/NewIssues";
import { INV_SHAPE, invTarget, invWord, requirementLabel, type Investigation, type Kept } from "../panes/initiatives";
import { age, FlowIndex, safeUrl, shortRef } from "../panes/needs";
import { wakeText } from "../panes/snooze";
import { ProgressMeter } from "../panes/ProgressMeter";
import { ProjectStatus } from "../panes/ProjectStatus";
import { livePr, prTitle, shortLabel } from "../panes/prs";
import { openPrMeta, prLinkLabel } from "../panes/queue";
import { titleOf, workerState, type PlanBrief, type Ticket } from "../panes/tickets";
import { useDispatch } from "../panes/useDispatch";
import { useBoard, useBoardStore } from "../store/react";
import type { TicketAction } from "../store/store";
import {
  backlogOf,
  blockedOpenPrs,
  blockerChains,
  cardLabel,
  cardView,
  BODY_TITLE,
  cardLeftSaid,
  ctxOf,
  isTargetCard,
  depsOf,
  downRows,
  downWhere,
  externalThreads,
  find,
  flowNodeOf,
  flowMode,
  flowSaid,
  goneSaid,
  goneText,
  graphNode,
  graphState,
  graphTarget,
  headOf,
  hitGroup,
  hitLabel,
  initRowOf,
  isCut,
  graphTicket,
  holdOrder,
  initAsks,
  initInvestigations,
  isPendingNode,
  joinedTarget,
  LAST_WORD,
  nodeOfHit,
  partTag,
  pendingSaid,
  pendingTicket,
  placeOf,
  resolve,
  slotsText,
  sortedWorkers,
  subjectKey,
  targetKey,
  ticketCards,
  ticketIds,
  ticketJourney,
  ticketStory,
  noteOf,
  prExact,
  prPart,
  requestedChanges,
  prPathRef,
  refNamer,
  stepOf,
  ticketIssueUrl,
  ticketPr,
  ticketRef,
  workerIds,
  workerKey,
  workerMins,
  zoomName,
  zoomPrs,
  zoomTickets,
  type DepEntry,
  type InitAskItem,
  type Suggested,
  type Ctx,
  type Hit,
  type Last,
  type Worker,
} from "./model";
import { epicRef } from "../graph/model";
import { useOpenRun } from "../graph/RunDialog";
import { useTraceOnGraph } from "../graph/trace";
import { DecisionCard, FullMsgBtn } from "./DecisionPanel";
import { DepEdit, EdgeActs, OptInSwitch } from "./DepEdit";
import { Btn, ExtLink, GoneContext, IdChips, PrPill, RcPanel, RefuseContext, Sec, T3Link, type Disclosure } from "./parts";
import { FlowArrow, JourneyStrip, StoryTimeline } from "./StoryTrack";
import { growFrom, settleIn } from "../layout/grow";
import { Icon } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { LEAVING, Leaving, useLeaving } from "../layout/leaving";
import { still, timing } from "../layout/spring";
import "./inspector.css";

export interface InspectorDrawerProps {
  onGoToCard(cardId: string | null): void;
  docked?: boolean;
  onLeave?: () => void;
}

type Msg = { state: "loading" } | { state: "ok"; body: string } | { state: "error"; error: string };

interface Shown {
  key: string;
  hit: Hit;
  ctx: Ctx;
}

interface Rc {
  sk: string;
  open: ReadonlySet<string>;
  peek: ReadonlySet<string>;
}

const EXTERNAL_TIP = "Blocked from outside: labelled blocked: external, or every open blocker is outside the covered repos";
const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
const MSG_CAP = 64;

const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Env {
  uid: string;
  ctx: Ctx;
  dis: Disclosure;
  busy: ReadonlySet<string>;
  go(target: InspectTarget): void;
  act(action: TicketAction, said: string): void;
  issue(i: NewIssueView, step: IssueStep, said: string, confirm?: IssueLaunchConfirm): void;
  issueBusy: readonly string[];
  goCard(id: string): void;
  msg(handle: string): Msg | undefined;
  say(text: string): void;
}

function actionKey(a: TicketAction): string {
  return "label" in a ? `${a.kind}:${a.label}` : `${a.kind}:${a.thread}`;
}

function Age({ iso, local, now }: { iso: string | null | undefined; local?: string | null; now: number }) {
  const text = iso && Date.parse(iso) ? age(iso, now) : (local ?? "");
  return text ? (
    <span className="num" title={iso ?? local ?? undefined}>
      {text}
    </span>
  ) : null;
}

function Meta({ parts }: { parts: ReactNode[] }) {
  const list = parts.filter((p) => p !== null && p !== undefined && p !== "" && p !== false);
  if (!list.length) return null;
  return (
    <p className="insp-meta">
      {list.map((p, i) => (
        <span key={i}>
          {i ? " · " : ""}
          {p}
        </span>
      ))}
    </p>
  );
}

function Pills({
  mark,
  word,
  pr,
  owner,
  paused,
  ext,
  place,
  node,
  env,
}: {
  mark: MarkState;
  word: string;
  pr: Ticket["pr"];
  owner: string;
  paused: boolean;
  ext: boolean;
  place: { repo: string; project: string };
  node: GraphNode | null;
  env: Env;
}) {
  const ms = node?.milestone?.title ? node.milestone : null;
  return (
    <div className="insp-pills">
      <Mark state={mark} word={word} pill />
      <PrPill pr={pr} owner={owner} scope="top" panel={`${env.uid}-rc-top`} dis={env.dis} />
      {paused ? <Mark state="pause" word="paused" pill /> : null}
      {ext ? (
        <span title={EXTERNAL_TIP}>
          <Mark state="external" word="external" pill />
        </span>
      ) : null}
      {place.repo ? (
        <span className="insp-chip" title={`Repository ${place.repo}`}>
          {place.repo}
        </span>
      ) : null}
      {place.project ? (
        <span className="insp-chip" title={`Project ${place.project}`}>
          {place.project}
        </span>
      ) : null}
      {node?.priority ? (
        <span className="insp-chip" title="Priority from its priority: label">
          {`priority: ${node.priority}`}
        </span>
      ) : null}
      {ms ? (
        <span className="insp-chip" title={`Milestone ${ms.title}${ms.dueOn ? `, due ${ms.dueOn.slice(0, 10)}` : ""}`}>
          {ms.title}
        </span>
      ) : null}
    </div>
  );
}

function ActBtn({ action, text, label, env }: { action: TicketAction; text: string; label: string; env: Env }) {
  return (
    <Btn label={label} busy={env.busy.has(actionKey(action))} onClick={() => env.act(action, label)}>
      {text}
    </Btn>
  );
}

function IssueLink({ href, label, tracker }: { href: string; label: string; tracker?: Ticket["tracker"] }) {
  const forge = forgeLabel({ url: href, tracker });
  const name = `Open issue ${label} on ${forge.name}`;
  return (
    <ExtLink className="insp-btn" href={href} label={name} title={name}>
      {forge === GITHUB ? "Issue" : `Issue on ${forge.name}`}
      <Icon name="open" small />
    </ExtLink>
  );
}

function PauseBtn({ thread, paused, label, env, worker }: { thread: string; paused: boolean; label: string; env: Env; worker?: boolean }) {
  const action: TicketAction = { kind: paused ? "resume" : "pause", thread };
  const verb = paused ? "Resume" : "Pause";
  const text = `${verb} ${worker ? "worker" : "ticket"}`;
  return (
    <Btn className={worker ? "insp-btn insp-quiet" : "insp-btn"} label={`${text} ${label}`} busy={env.busy.has(actionKey(action))} onClick={() => env.act(action, `${verb} ${label}`)}>
      {text}
    </Btn>
  );
}

function LaunchBtns({ t, label, env }: { t: Ticket; label: string; env: Env }) {
  const pa = pendingActs(t);
  if (!t.launchId) return null;
  return (
    <>
      {pa.retry ? <ActBtn action={{ kind: "retry", label: t.label, launchId: t.launchId }} text="Retry launch" label={`Retry the launch of ${label}`} env={env} /> : null}
      {pa.drop ? <ActBtn action={{ kind: "drop", label: t.label, launchId: t.launchId }} text="Drop launch" label={`Drop the launch of ${label}`} env={env} /> : null}
    </>
  );
}

function FullBtn({ c }: { c: PlacedCard }) {
  const open = useOpenFull();
  const { close } = useInspector();
  const key = cardKey(c);
  const live = useBoard((s) => !!s.board?.cards.some((x) => cardKey(x) === key));
  const gone = useContext(GoneContext);
  const refuse = useContext(RefuseContext);
  if (!live && !refuse) return null;
  return (
    <IconButton
      icon="message"
      labelled
      label="Full message"
      name={`Full message for card ${cardLabel(c)}`}
      className="insp-btn"
      aria-haspopup="dialog"
      aria-disabled={gone || undefined}
      onClick={(e) => {
        if (gone) return refuse?.();
        if (canShowModal()) return open(key, e.currentTarget);
        close(false);
        open(key, null);
      }}
    />
  );
}

function CardItem({ c, inspected, env }: { c: PlacedCard; inspected: boolean; env: Env }) {
  return (
    <li className="insp-card-li" data-inspected={inspected ? "true" : undefined}>
      <DecisionCard c={c} inspected={inspected} ctx={env.ctx} goCard={env.goCard} say={env.say} />
    </li>
  );
}

type PlanRead = { key: string; plan: SplitPlan } | { key: string; error: string } | null;

const prsWord = (n: number | undefined) => (n ? `${n} PR${n === 1 ? "" : "s"}` : undefined);

function PlanSec({ brief, cards, label, env }: { brief: PlanBrief | null; cards: readonly PlacedCard[]; label: string; env: Env }) {
  const store = useBoardStore();
  const held = cards.find((c) => brief && c.plan?.id === brief.id) ?? cards.find((c) => c.plan) ?? null;
  const newer = brief && held?.plan && held.plan.id !== brief.id ? brief.id : null;
  const key = brief ? `${brief.id}:${brief.rev ?? 0}` : "";
  const [read, setRead] = useState<PlanRead>(null);
  useEffect(() => {
    if (held || !brief) return;
    let live = true;
    store.readPlan(brief.id).then(
      (plan) => live && setRead({ key, plan }),
      (e: unknown) => live && setRead({ key, error: errText(e) }),
    );
    return () => {
      live = false;
    };
  }, [store, brief, key, held]);
  const got = read?.key === key ? read : null;
  const plan = held?.plan ?? (got && "plan" in got ? got.plan : null);
  return (
    <Sec uid={env.uid} name="plan" title="Split plan" n={prsWord(held?.plan?.prs.length ?? brief?.prs)}>
      {held ? (
        <span className="insp-cacts">
          <FullBtn c={held} />
        </span>
      ) : null}
      {newer ? <p className="insp-meta">{`This is the plan ${label}'s open card asks about. The ticket has made a newer plan, ${newer}, since.`}</p> : null}
      {plan ? (
        <SplitSummary plan={plan} />
      ) : (
        <p className="insp-meta">{got && "error" in got ? `The split plan for ${label} did not load: ${got.error}` : "Loading the split plan."}</p>
      )}
    </Sec>
  );
}

function MsgBody({ head, handle, at, env }: { head: string; handle: string | null; at: string | null | undefined; env: Env }) {
  const m = handle ? env.msg(handle) : undefined;
  const full = m?.state === "ok";
  return (
    <RefTime at={at}>
      <Markdown blocks={mdBlocks(full ? m.body : head, !!handle && !full)} className="md insp-text" />
    </RefTime>
  );
}

function msgSaid(m: Msg | undefined): string {
  if (m?.state === "loading") return "Loading the full message.";
  if (m?.state === "error") return `The full message did not load: ${m.error}`;
  return "";
}

const HOLD_WORD = { holds: "Holds this issue", waits: "Waits on this issue" } as const;
const HOLD_TITLE = {
  holds: "File-conflict serialization is on and the other ticket is running, so this issue waits until it finishes.",
  waits: "File-conflict serialization is on and this issue's ticket is running, so the other issue waits until it finishes.",
} as const;

const plural = (k: number, one: string) => `${k} ${k === 1 ? one : `${one}s`}`;

function Tog({ open, set, controls, label, children }: { open: boolean; set: (v: boolean) => void; controls: string; label?: string; children: ReactNode }) {
  return (
    <button type="button" className="insp-tog" aria-expanded={open} aria-controls={controls} aria-label={label} onClick={() => set(!open)}>
      {children}
    </button>
  );
}

function Items({ e }: { e: DepEntry }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  if (!e.items.length) return null;
  return (
    <>
      <Tog open={open} set={setOpen} controls={id} label={`${open ? "Hide" : "Show"} ${plural(e.items.length, e.noun)} shared with ${e.label}`}>
        {plural(e.items.length, e.noun)}
      </Tog>
      <span id={id} className="insp-detail" hidden={!open}>
        {open ? e.items.join(", ") : null}
      </span>
    </>
  );
}

function DepItem({ n, e, env }: { n: GraphNode; e: DepEntry; env: Env }) {
  return (
    <>
      {e.why ? <span className="insp-why">{e.why}</span> : null}
      {e.node ? (
        <Btn
          className="insp-link insp-depbtn"
          label={`Inspect ${e.label}${e.title ? `: ${e.title}` : ""}${e.state ? `, ${e.state[1]}` : ""}`}
          title={e.label}
          onClick={() => env.go(graphTarget(e.node as GraphNode, env.ctx))}
        >
          <span className="insp-chip">{e.label}</span>
        </Btn>
      ) : (
        <span className="insp-chip insp-gone-dep" title={e.label}>
          {e.label}
        </span>
      )}
      {e.state ? <Mark state={e.state[0]} word={e.state[1]} pill /> : null}
      {e.hold ? (
        <span className="insp-hold" data-hold={e.hold} title={HOLD_TITLE[e.hold]}>
          {HOLD_WORD[e.hold]}
        </span>
      ) : null}
      {e.tag ? (
        <span className="insp-tag" title={BODY_TITLE}>
          {e.tag}
        </span>
      ) : null}
      {e.detail ? (
        <span className="insp-detail" title={e.detail}>
          {e.detail}
        </span>
      ) : null}
      <Items e={e} />
      <EdgeActs n={n} rowKey={e.act} otherId={e.id} src={e.src} label={e.label} say={env.say} />
    </>
  );
}

function SugList({ n, list, env }: { n: GraphNode; list: readonly DepEntry[]; env: Env }) {
  return (
    <ul className="insp-sug-list">
      {list.map((e) => (
        <li key={`${e.act}|${e.id}`} data-dep={e.act}>
          <DepItem n={n} e={e} env={env} />
        </li>
      ))}
    </ul>
  );
}

function SuggestedLinks({ n, s, env }: { n: GraphNode; s: Suggested; env: Env }) {
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const [hub, setHub] = useState(false);
  const id = useId();
  if (!s.total) return null;
  return (
    <div className="insp-sug" data-sug="">
      <Tog open={open} set={setOpen} controls={`${id}-body`}>
        {`Suggested links (${s.total})`}
      </Tog>
      <div id={`${id}-body`} className="insp-sug-body" role="group" aria-label={`Suggested links, ${plural(s.total, "link")}`} hidden={!open}>
        {open ? (
          <>
            <p className="insp-meta">{s.said}</p>
            {s.shown.length ? <SugList n={n} list={s.shown} env={env} /> : null}
            {s.rest.length ? (
              <>
                <Tog open={all} set={setAll} controls={`${id}-rest`}>
                  {`${all ? "Hide" : "Show"} ${plural(s.rest.length, "more link")}`}
                </Tog>
                <div id={`${id}-rest`} hidden={!all}>
                  {all ? <SugList n={n} list={s.rest} env={env} /> : null}
                </div>
              </>
            ) : null}
            {s.hub ? (
              <>
                <Tog open={hub} set={setHub} controls={`${id}-hub`}>
                  {`Shares ${plural(s.hub.files.length, "common file")} with ${plural(s.hub.list.length, "issue")}`}
                </Tog>
                <div id={`${id}-hub`} hidden={!hub}>
                  {hub ? (
                    <>
                      <p className="insp-detail">{s.hub.files.join(", ")}</p>
                      <SugList n={n} list={s.hub.list} env={env} />
                    </>
                  ) : null}
                </div>
              </>
            ) : null}
          </>
        ) : null}
      </div>
    </div>
  );
}

function DepsSec({ n, env, extra }: { n: GraphNode; env: Env; extra?: ReactNode }) {
  const deps = depsOf(n, env.ctx);
  const canEdit = !!(n.repo && typeof n.number === "number" && (env.ctx.fx.view?.graph?.nodes.length ?? 0) > 0);
  const quietEmpty = !deps.rows.length && !deps.warnings.length && !deps.suggested.total && !deps.lane;
  return (
    <Sec uid={env.uid} name="deps" title="Dependencies" quietHead={quietEmpty}>
      {deps.lane ? <p className="insp-lane">{deps.lane}</p> : null}
      {deps.warnings.length ? (
        <div className="insp-warns" role="status">
          <ul>
            {deps.warnings.map((w, i) => (
              <li key={i} data-kind={w.kind}>
                {w.message}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {deps.rows.length || deps.suggested.total ? (
        <div className="insp-deps">
          {deps.rows.map((r) => (
            <div key={r.key} className="insp-dep" data-dep={r.key} role="group" aria-label={`${r.name}, ${plural(r.list.length, "issue")}`}>
              <span className="insp-dep-k">
                {r.key === "blockedBy" || r.key === "parent" || r.key === "prStack" || r.key === "fileConflict" ? (
                  <FlowArrow dir="in" />
                ) : (
                  <FlowArrow dir="out" />
                )}
                <span>{r.name}</span>
              </span>
              <ul>
                {r.list.map((e) => (
                  <li key={`${e.id}|${e.detail}`}>
                    <DepItem n={n} e={e} env={env} />
                  </li>
                ))}
                {r.more && deps.moreUrl ? (
                  <li>
                    <ExtLink href={deps.moreUrl}>{`and more ${onForge(deps.moreUrl)}`}</ExtLink>
                  </li>
                ) : null}
              </ul>
            </div>
          ))}
          <SuggestedLinks key={n.id} n={n} s={deps.suggested} env={env} />
        </div>
      ) : null}
      {quietEmpty ? (
        <div className="insp-deps-foot">
          <p className="insp-meta">No dependencies</p>
          {extra}
          {canEdit ? <DepEdit key={n.id} n={n} say={env.say} /> : null}
        </div>
      ) : (
        <>
          {extra}
          {canEdit ? <DepEdit key={n.id} n={n} say={env.say} /> : null}
        </>
      )}
    </Sec>
  );
}

function DownSec({ n, env }: { n: GraphNode | null; env: Env }) {
  const rows = n ? downRows(n, env.ctx) : [];
  if (!rows.length) return null;
  const direct = rows.filter((d) => d.direct).length;
  return (
    <Sec uid={env.uid} name="down" title="Downstream impact" n={`${direct} direct · ${rows.length} transitive`}>
      <table className="insp-down">
        <thead>
          <tr>
            <th scope="col">Issue</th>
            <th scope="col">Held as</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((d) => (
            <tr key={d.id}>
              <td>
                {d.node ? (
                  <Btn className="insp-link insp-zk" onClick={() => env.go(graphTarget(d.node as GraphNode, env.ctx))}>
                    {shortRef(d.id)}
                  </Btn>
                ) : (
                  <span className="insp-zk">{shortRef(d.id)}</span>
                )}
                {d.repo ? <span className="insp-ztag insp-x">{`cross-repo ${d.repo}`}</span> : null}
                {d.init ? <span className="insp-ztag">{d.init}</span> : null}
              </td>
              <td>{d.direct ? "Direct unlock" : `Transitive${d.via ? ` via ${shortRef(d.via)}` : ""}`}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Sec>
  );
}

function TicketHead({ t, settled, sub, env }: { t: Ticket; settled: boolean; sub: InspectTarget & { kind: "ticket" }; env: Env }) {
  const { ctx } = env;
  const cards = ticketCards(t, ctx, settled);
  const workers = sortedWorkers(t, cards);
  const fw = sub.worker ? (workers.find((w) => workerKey(w) === sub.worker) ?? null) : null;
  const pr = ticketPr(t, fw, sub.pr);
  const journey = ticketJourney(t, cards, settled, pr, ctx.now);
  const ext = !settled && !t.done && !!t.thread && externalThreads(ctx).has(t.thread);
  const paused = !settled && !t.done && !!t.paused;
  const prPill = !cards.length || requestedChanges(pr);
  const prInline = prPill || paused || ext ? (
    <>
      {prPill ? <PrPill pr={pr} owner={t.label} scope="top" panel={`${env.uid}-rc-top`} dis={env.dis} /> : null}
      {paused ? <Mark state="pause" word="paused" pill /> : null}
      {ext ? (
        <span title={EXTERNAL_TIP}>
          <Mark state="external" word="external" pill />
        </span>
      ) : null}
    </>
  ) : null;
  return (
    <div className="insp-head-station">
      <JourneyStrip journey={journey} prSlot={prInline} now={ctx.now} hasDecision={cards.length > 0} />
      <RcPanel pr={pr} scope="top" id={`${env.uid}-rc-top`} dis={env.dis} />
    </div>
  );
}

const layoutHeight = (el: Element | null | undefined) => (el ? parseFloat(getComputedStyle(el).height) || 0 : 0);

function useHeldHeight(filled: boolean, held: boolean) {
  const slot = useRef<HTMLDivElement>(null);
  const last = useRef<number | null>(null);
  useLayoutEffect(() => {
    const box = slot.current;
    if (!box) return;
    const head = box.closest(".insp-body")?.previousElementSibling;
    if (held) {
      box.style.minBlockSize = last.current === null ? "" : `${Math.max(0, last.current - layoutHeight(head))}px`;
      return;
    }
    box.style.minBlockSize = "";
    const note = () => {
      last.current = layoutHeight(head) + layoutHeight(box);
    };
    note();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(note);
    watch.observe(box);
    if (head) watch.observe(head);
    return () => watch.disconnect();
  }, [filled, held]);
  return slot;
}

function TicketBody({ t, settled, sub, left, env }: { t: Ticket; settled: boolean; sub: InspectTarget & { kind: "ticket" }; left: string; env: Env }) {
  const { ctx } = env;
  const cards = ticketCards(t, ctx, settled);
  const askSlot = useHeldHeight(cards.length > 0, !!left);
  const workers = sortedWorkers(t, cards);
  const fw = sub.worker ? (workers.find((w) => workerKey(w) === sub.worker) ?? null) : null;
  const pr = ticketPr(t, fw, sub.pr);
  const story = ticketStory(t, cards, settled, ctx);
  const gn = flowNodeOf({ kind: "ticket", t, settled }, ctx);
  const prl = livePr(pr);
  const gh = ticketIssueUrl(t);
  const link = safeUrl(t.link);
  const last = t.last as Last | null | undefined;
  const latest = (t.latest && t.latest !== t.last ? t.latest : null) as Last | null;
  const primaryMsg = latest?.head ? latest : last;
  const cut = isCut(primaryMsg);
  const handle = cut ? (primaryMsg?.handle ?? null) : null;
  const lastWord = primaryMsg
    ? (LAST_WORD[primaryMsg.kind ?? ""] ?? "Latest message") +
      (primaryMsg.kind === "gate" && (primaryMsg.dismissed || primaryMsg.answered) ? (primaryMsg.dismissed ? ", dismissed" : ", answered") : "")
    : "Activity";
  const hasStory = story.steps.length > 0 || !!primaryMsg;
  const grp = hitGroup({ kind: "ticket", t, settled }, ctx);
  const grpRow = grp ? initRowOf({ kind: "init", g: grp }, ctx) : null;

  const actionsBar = (
    <div className="insp-acts" role="group" aria-label="Actions">
      {gh ? <IssueLink href={gh} label={t.label} tracker={t.tracker} /> : null}
      {prl ? (
        <ExtLink className="insp-btn" href={prl.url} label={`Open ${changeRef(prl)} for ${t.label} ${onForge(prl.url)}`} title={`${changeRef(prl)} ${onForge(prl.url)}`}>
          {changeRef(prl) + forgeTag(prl.url)}
          <Icon name="open" small />
        </ExtLink>
      ) : null}
      {link ? (
        <T3Link className="insp-btn" href={link} label={`Open the T3 thread for ${t.label}`}>
          T3 thread
          <Icon name="open" small />
        </T3Link>
      ) : null}
      {!settled && !t.done && t.thread && t.joined !== false ? <PauseBtn thread={t.thread} paused={!!t.paused} label={t.label} env={env} /> : null}
      {!settled ? <LaunchBtns t={t} label={t.label} env={env} /> : null}
      {!settled && t.done && t.thread ? <ActBtn action={{ kind: "settle", thread: t.thread }} text="Settle" label={`Settle ${t.label}`} env={env} /> : null}
      {settled && t.thread ? <ActBtn action={{ kind: "restore", thread: t.thread }} text="Restore" label={`Restore ${t.label}`} env={env} /> : null}
    </div>
  );

  const workersSec = workers.length ? (
    <Sec uid={env.uid} name="workers" title="Workers" n={workers.length}>
      <ul className="insp-list insp-crew">
        {workers.map((w, i) => (
          <WorkerItem key={workerKey(w) || i} w={w} t={t} cards={cards} inspected={!!sub.worker && sub.worker === workerKey(w)} alone={workers.length === 1} panel={`${env.uid}-rc-w${i}`} env={env} />
        ))}
      </ul>
    </Sec>
  ) : null;

  const timelineSec = hasStory ? (
    <Sec uid={env.uid} name="latest" title={primaryMsg ? lastWord : "Timeline"} n={story.steps.length > 1 ? story.steps.length : undefined}>
      <StoryTimeline
        story={story}
        now={ctx.now}
        latestBody={
          primaryMsg ? (
            <MsgBody head={primaryMsg.head ?? ""} handle={handle} at={primaryMsg.iso} env={env} />
          ) : story.entries[0]?.text ? (
            <MsgBody head={story.entries[0].text} handle={null} at={story.entries[0].iso} env={env} />
          ) : null
        }
        latestMeta={
          primaryMsg ? (
            <Meta parts={[<Age key="a" iso={primaryMsg.iso} local={primaryMsg.at} now={ctx.now} />, msgSaid(handle ? env.msg(handle) : undefined)]} />
          ) : story.entries[0] ? (
            <Meta
              parts={[
                story.entries[0].stage,
                <Age key="a" iso={story.entries[0].iso} local={story.entries[0].local} now={ctx.now} />,
                t.activeSlots && t.activeSlots > 1 ? `${t.activeSlots} slots` : null,
              ]}
            />
          ) : null
        }
      />
    </Sec>
  ) : null;

  return (
    <>
      {left || cards.length ? (
        <div ref={askSlot} className="insp-ask-slot">
          {left ? <p className="insp-gone">{left}</p> : null}
          {cards.length ? (
            <Sec uid={env.uid} name="needs" title="Needs you" n={cards.length} quietHead={cards.length === 1}>
              <ul className="insp-list insp-dc-list">
                {cards.map((c) => (
                  <CardItem key={c.id} c={c} inspected={sub.card === c.id && isTargetCard(sub, c)} env={env} />
                ))}
              </ul>
            </Sec>
          ) : null}
        </div>
      ) : null}

      {actionsBar}

      {t.plan?.id || cards.some((c) => c.plan) ? <PlanSec brief={t.plan?.id ? t.plan : null} cards={cards} label={t.label} env={env} /> : null}

      {fw ? workersSec : timelineSec}
      {fw ? timelineSec : workersSec}

      {!cards.length && grp && grpRow ? (
        <div className="insp-ctx-bar">
          <Btn className="insp-link insp-ctx-name" label={`Inspect initiative ${zoomName(grp)}`} onClick={() => env.go({ kind: "init", key: grp.id })}>
            {zoomName(grp)}
          </Btn>
          <ProgressMeter x={grpRow} />
        </div>
      ) : null}

      <DownSec n={nodeOfHit({ kind: "ticket", t, settled }, ctx)} env={env} />
      {gn ? <DepsSec n={gn} env={env} extra={!settled ? <OptInSwitch n={gn} say={env.say} /> : null} /> : null}
    </>
  );
}

function WorkerItem({ w, t, cards, inspected, alone, panel, env }: { w: Worker; t: Ticket; cards: readonly PlacedCard[]; inspected: boolean; alone: boolean; panel: string; env: Env }) {
  const st = workerState(w, cards);
  const mins = workerMins(w, st, env.ctx.now);
  const name = shortLabel(w, t);
  const link = safeUrl(w.link);
  const scope = `w:${workerKey(w)}`;
  const up = w.upAt && Date.parse(w.upAt) ? age(w.upAt, env.ctx.now) : (w.lastUp ?? "");
  return (
    <li className="insp-w" data-worker={workerKey(w)} data-inspected={inspected ? "true" : undefined} data-state={st}>
      <Mark state={st} word={WORDS[st]} mins={mins} pill />
      <span className="insp-wn" title={w.label}>
        {link ? (
          <T3Link href={link} label={`Open worker thread ${w.label ?? name}, ${WORDS[st]}`}>
            {name}
          </T3Link>
        ) : (
          name
        )}
        {inspected && !alone ? <span className="insp-w-focus">selected</span> : null}
        {up ? <span className="insp-w-age num">{up}</span> : null}
      </span>
      <span className="insp-wa">
        <PrPill pr={w.pr} owner={w.label ?? name} scope={scope} panel={panel} dis={env.dis} />
        {w.thread && w.joined !== false && !w.done ? <PauseBtn thread={w.thread} paused={!!w.paused} label={w.label ?? name} env={env} worker /> : null}
      </span>
      <RcPanel pr={w.pr} scope={scope} id={panel} dis={env.dis} />
    </li>
  );
}

function CardBody({ c, env }: { c: PlacedCard; env: Env }) {
  const k = cardView(c);
  const l = k.ask.link;
  const link = safeUrl(c.link);
  const href = l ? safeUrl(l.href) : null;
  return (
    <>
      <Pills mark={k.mark} word={k.word} pr={null} owner={c.label ?? c.id} paused={false} ext={false} place={placeOf(c.repo, c.project)} node={null} env={env} />
      <DecisionCard c={c} standalone ctx={env.ctx} goCard={env.goCard} say={env.say} />
      <div className="insp-acts" role="group" aria-label="Actions">
        {l && href ? (
          <ExtLink className="insp-btn" href={href} label={`${l.text} for card ${cardLabel(c)}`}>
            {l.text + (isForgeUrl(href) && !l.text.endsWith(onForge(href)) ? ` ${onForge(href)}` : "")}
          </ExtLink>
        ) : null}
        {link ? (
          <T3Link className="insp-btn" href={link} label={`Open the T3 thread for ${cardLabel(c)}`}>
            T3 thread
            <Icon name="open" small />
          </T3Link>
        ) : null}
        <FullBtn c={c} />
        <Btn label={`Go to card ${cardLabel(c)} in Needs you`} onClick={() => env.goCard(c.id)}>
          {`Go to card ${c.id}`}
        </Btn>
      </div>
      <DownSec n={nodeOfHit({ kind: "card", c }, env.ctx)} env={env} />
      <Sec uid={env.uid} name="note" title="Message">
        <MsgBody head={c.text} handle={null} at={c.at} env={env} />
        <Meta parts={[<Age key="a" iso={c.at} local={c.atLocal} now={env.ctx.now} />]} />
      </Sec>
    </>
  );
}

function IssueBody({ n, env }: { n: GraphNode; env: Env }) {
  const { ctx } = env;
  const [mk, word] = graphState(n, ctx);
  const label = n.label || n.id;
  const pt = pendingTicket(n, ctx);
  const openPrs = blockedOpenPrs(n, ctx);
  const said = flowSaid(n, ctx);
  const t3 = safeUrl(n.ticket?.link);
  const gh = safeUrl(n.url);
  const ep = epicRef(n, (id) => graphNode(ctx, id), !!ctx.fx.view?.enabled);
  return (
    <>
      <Pills
        mark={mk}
        word={word}
        pr={null}
        owner={label}
        paused={false}
        ext={n.external && mk !== "external"}
        place={placeOf(n.repo || pt?.repo || "", pt?.project)}
        node={n}
        env={env}
      />
      <div className="insp-acts" role="group" aria-label="Actions">
        {gh ? <IssueLink href={gh} label={label} /> : null}
        {pt ? <LaunchBtns t={pt} label={label} env={env} /> : null}
        {t3 ? (
          <T3Link className="insp-btn" href={t3} label={`Open the T3 thread for ${label}`}>
            T3 thread
            <Icon name="open" small />
          </T3Link>
        ) : null}
        {ep ? <RunBtn epic={ep} label={label} /> : null}
      </div>
      <OptInSwitch n={n} say={env.say} />
      <DownSec n={n} env={env} />
      {said || openPrs.length ? (
        <Sec uid={env.uid} name="note" title={isPendingNode(n) && !flowMode(ctx) ? "Ticket" : "Flow"}>
          {said ? <p className="insp-meta">{said}</p> : null}
          {openPrs.length ? (
            <ul className="insp-list" aria-label="Holding open pull requests">
              {openPrs.map((p) => {
                const prLabel = prLinkLabel(p, n.repo);
                const meta = openPrMeta(p);
                const href = safeUrl(p.url);
                return (
                  <li key={`${p.repo}#${p.number}`}>
                    {href ? (
                      <ExtLink className="insp-link" href={href} label={`Open ${prLabel} (${meta}) ${onForge(href)}`}>
                        {prLabel}
                      </ExtLink>
                    ) : (
                      <span>{prLabel}</span>
                    )}{" "}
                    <span className="insp-meta">{`(${meta})`}</span>
                    {p.title ? <span className="insp-detail">{` ${p.title}`}</span> : null}
                  </li>
                );
              })}
            </ul>
          ) : null}
        </Sec>
      ) : null}
      <DepsSec n={n} env={env} />
    </>
  );
}

function RunBtn({ epic, label }: { epic: string; label: string }) {
  const openRun = useOpenRun();
  const gone = useContext(GoneContext);
  return (
    <button
      type="button"
      className="insp-btn"
      aria-label={`Launch epic ${label} as a flow run`}
      aria-disabled={gone || undefined}
      onClick={(e) => {
        if (!gone) openRun({ kind: "epic", epic }, e.currentTarget);
      }}
    >
      Launch epic…
    </button>
  );
}

function TraceBtn({ id }: { id: string }) {
  const trace = useTraceOnGraph();
  return (
    <Btn label={`Trace ${shortRef(id)} on the dependency graph`} onClick={() => trace(id)}>
      Trace on Graph
    </Btn>
  );
}

const WHY_TITLE: Readonly<Record<NewIssueView["disposition"], string>> = { triage: "Why it waits", routed: "Where its work is", closed: "Closed", dismissed: "Dismissed" };

interface PreparedRelaunch {
  id: string;
  target: string;
  nodeId: string | null;
  stoppedWhy: string | null;
}

function NewBody({ i, env }: { i: NewIssueView; env: Env }) {
  const gone = useContext(GoneContext);
  const L = newLabels(i);
  const st = statusOf(i);
  const covers = coversOf(i);
  const gh = safeUrl(i.url);
  const th = safeUrl(i.threadLink);
  const who = i.threadTitle || "an unknown thread";
  const disposition = i.dismissed ? "dismissed" : i.disposition;
  const launching = env.issueBusy.includes(actKey(i.id, "launch"));
  const [prep, setPrep] = useState<PreparedRelaunch | null>(null);
  const relaunchBtn = useRef<HTMLButtonElement>(null);
  const confirmBtn = useRef<HTMLButtonElement>(null);
  const nodeId = i.github?.nodeId ?? null;
  const activePrep = prep && prep.id === i.id ? prep : null;
  const liveValid =
    !gone &&
    activePrep !== null &&
    L.canRelaunch &&
    L.relaunchTarget === activePrep.target &&
    nodeId === activePrep.nodeId;
  const liveStopWhy =
    activePrep === null || liveValid
      ? null
      : gone
        ? `${activePrep.target} is no longer in Triage.`
        : disposition === "closed"
          ? `${activePrep.target} was confirmed closed on GitHub.`
          : disposition === "dismissed"
            ? `${activePrep.target} was dismissed.`
            : disposition === "routed"
              ? `${activePrep.target} is already covered by active work.`
              : nodeId !== activePrep.nodeId
                ? `${activePrep.target} no longer matches the verified GitHub issue identity.`
                : L.relaunchTarget !== activePrep.target
                  ? `The verified target changed from ${activePrep.target} to ${L.relaunchTarget ?? "unknown"}.`
                  : (L.relaunchBlocked ?? "GitHub no longer confirms a current open state.");
  const prepStopWhy = activePrep?.stoppedWhy ?? liveStopWhy;
  const prepValid = activePrep !== null && !prepStopWhy;
  const prepStopped = activePrep !== null && prepStopWhy !== null;
  useEffect(() => {
    if (activePrep && !activePrep.stoppedWhy && liveStopWhy) {
      setPrep((prev) => (prev && prev.id === activePrep.id ? { ...prev, stoppedWhy: liveStopWhy } : prev));
    }
  }, [activePrep, liveStopWhy]);
  const ghState = i.github?.state ?? "unknown";
  const ghParts: ReactNode[] = [
    `GitHub: ${ghState}`,
    i.github?.checkedAt ? (
      <>
        checked <Age iso={i.github.checkedAt} local={i.checkedAtLocal} now={env.ctx.now} />
      </>
    ) : null,
    disposition === "closed" && i.github?.closedAt ? (
      <>
        closed <Age iso={i.github.closedAt} now={env.ctx.now} />
      </>
    ) : null,
    i.github?.stale ? (
      <>
        stale ({i.github.stale.reason}) since <Age iso={i.github.stale.since} now={env.ctx.now} />
      </>
    ) : null,
  ];
  return (
    <>
      <Pills mark={st.mark} word={st.word} pr={null} owner={i.label} paused={false} ext={false} place={{ repo: i.repo, project: "" }} node={null} env={env} />
      <div className="insp-acts" role="group" aria-label="Actions">
        {gh ? <IssueLink href={gh} label={i.label} /> : null}
        {th ? (
          <T3Link className="insp-btn" href={th} label={`Open the thread that filed ${i.label}`}>
            Filing thread
            <Icon name="open" small />
          </T3Link>
        ) : null}
        {L.route ? <RouteAct i={i} route={L.route} className="insp-btn" /> : null}
        {L.canLaunch ? (
          <Btn label={L.launchSaid} busy={launching} onClick={() => env.issue(i, "launch", L.launchSaid)}>
            {launching ? "Launching..." : L.launch}
          </Btn>
        ) : null}
        {L.canRelaunch && L.relaunchTarget ? (
          <button
            ref={relaunchBtn}
            type="button"
            className="insp-btn"
            aria-disabled={gone || undefined}
            aria-expanded={prepValid}
            aria-label={`Relaunch ${L.relaunchTarget}`}
            title={`Confirm relaunch for explicit target ${L.relaunchTarget}`}
            onClick={() => {
              if (gone || !L.canRelaunch || !L.relaunchTarget) return;
              if (prepValid) {
                setPrep(null);
              } else {
                setPrep({ id: i.id, target: L.relaunchTarget, nodeId, stoppedWhy: null });
                requestAnimationFrame(() => confirmBtn.current?.focus());
              }
            }}
          >
            Relaunch…
          </button>
        ) : null}
        <Btn label={L.flipSaid} busy={env.issueBusy.includes(actKey(i.id, L.flipStep))} onClick={() => env.issue(i, L.flipStep, L.flipSaid)}>
          {L.flip}
        </Btn>
      </div>
      {prepValid ? (
        <div className="insp-relaunch" role="region" aria-label={`Confirm relaunch of ${activePrep.target}`}>
          <p className="insp-meta">
            Relaunch verified open issue <span className="insp-chip">{activePrep.target}</span> as a new ticket?
            {activePrep.nodeId ? " GitHub issue identity is rechecked before dispatch." : ""}
          </p>
          <div className="insp-acts">
            <button
              ref={confirmBtn}
              type="button"
              className="insp-btn insp-primary"
              aria-disabled={launching || undefined}
              aria-busy={launching || undefined}
              onClick={() => {
                if (gone || launching || !prepValid || !L.canRelaunch || L.relaunchTarget !== activePrep.target) return;
                env.issue(i, "launch", `Relaunch ${activePrep.target}`, {
                  target: activePrep.target,
                  nodeId: activePrep.nodeId,
                  relaunch: true,
                });
              }}
            >
              {launching ? "Relaunching..." : `Confirm relaunch ${activePrep.target}`}
            </button>
            <button
              type="button"
              className="insp-btn"
              disabled={launching}
              onClick={(e) => {
                (relaunchBtn.current ?? e.currentTarget.closest<HTMLElement>(".insp")?.querySelector<HTMLElement>("h2"))?.focus();
                setPrep(null);
              }}
            >
              Cancel
            </button>
          </div>
        </div>
      ) : prepStopped ? (
        <div className="insp-relaunch insp-relaunch-stopped" role="status">
          <p className="insp-meta">Relaunch stopped: {prepStopWhy}</p>
          <div className="insp-acts">
            <button
              type="button"
              className="insp-btn"
              onClick={(e) => {
                (relaunchBtn.current ?? e.currentTarget.closest<HTMLElement>(".insp")?.querySelector<HTMLElement>("h2"))?.focus();
                setPrep(null);
              }}
            >
              Close
            </button>
          </div>
        </div>
      ) : null}
      {i.why || i.github ? (
        <Sec uid={env.uid} name="why" title={WHY_TITLE[disposition]}>
          {i.why ? <p className="insp-meta">{i.why}</p> : null}
          {!i.dismissed ? <Meta parts={ghParts} /> : null}
          {L.canRelaunch && L.relaunchTarget ? (
            <p className="insp-meta">
              Verified open on GitHub as <span className="insp-chip">{L.relaunchTarget}</span>. Relaunch starts a new ticket for that explicit target after confirmation.
            </p>
          ) : L.relaunchBlocked ? (
            <p className="insp-meta">{L.relaunchBlocked}</p>
          ) : null}
        </Sec>
      ) : null}
      {covers.length ? (
        <Sec uid={env.uid} name="cover" title={disposition === "routed" ? "Covered by" : "Previous coverage"} n={covers.length}>
          <ul className="insp-list insp-cover">
            {covers.map((c) => (
              <li key={`${c.kind}:${c.thread}:${coverPr(c)?.number ?? ""}`} className="insp-w">
                <CoverBadge c={c} label={i.label} />
                <span className="insp-meta">{coverOf(c)?.said}</span>
              </li>
            ))}
          </ul>
        </Sec>
      ) : null}
      <Sec uid={env.uid} name="note" title={i.note ? "Note from the filing thread" : "Filed"}>
        {i.note ? <Markdown blocks={mdBlocks(i.note)} className="md insp-text" /> : null}
        <Meta
          parts={[
            i.dismissed ? "Dismissed" : `Filed by ${who}`,
            <Age key="a" iso={i.dismissed ? i.dismissedAt : i.at} local={i.dismissed ? i.dismissedAtLocal : i.atLocal} now={env.ctx.now} />,
          ]}
        />
      </Sec>
    </>
  );
}

function useHeld<T>(scope: string, items: readonly T[], keyOf: (x: T) => string): Kept<T>[] {
  const was = useRef<{ scope: string; map: Map<string, T> } | null>(null);
  const { list, next } = holdOrder(items, keyOf, was.current?.scope === scope ? was.current.map : null);
  useLayoutEffect(() => {
    was.current = { scope, map: next };
  });
  return list;
}

function Held({ gone, said, env, children }: { gone: boolean; said: string; env: Env; children: ReactNode }) {
  const outer = useContext(GoneContext);
  const refuse = useContext(RefuseContext);
  return (
    <GoneContext.Provider value={outer || gone}>
      <RefuseContext.Provider value={gone ? () => env.say(said) : refuse}>
        {children}
        {gone ? <span className="sr">{said}</span> : null}
      </RefuseContext.Provider>
    </GoneContext.Provider>
  );
}

function AskItem({ k, name, env }: { k: Kept<InitAskItem>; name: (ref: string) => string; env: Env }) {
  const a = k.x;
  const v = cardView(a.c);
  const ref = name(a.ref);
  const until = a.snoozed ? wakeAt(a.c) : null;
  const thread = a.thread;
  const node = thread ? null : graphNode(env.ctx, a.ref);
  const filter = useBoardFilter();
  const wakes = until !== null ? `Snoozed, wakes ${wakeText(until, env.ctx.now)}` : a.snoozed ? "Snoozed" : "";
  const goTo = (id: string) => (filter.on && !filter.card(a.c) ? env.say(`${a.c.id} is hidden by the filter. Clear the filter to reach it.`) : env.goCard(id));
  if (!a.snoozed) {
    const refEl = thread ? (
      <Btn className="insp-link insp-zk" label={`Inspect ${ref}`} onClick={() => env.go({ kind: "ticket", key: thread, worker: null, card: a.c.id })}>
        {ref}
      </Btn>
    ) : node ? (
      <Btn className="insp-link insp-zk" label={`Inspect ${ref}`} onClick={() => env.go(graphTarget(node, env.ctx))}>
        {ref}
      </Btn>
    ) : (
      <span className="insp-zk">{ref}</span>
    );
    const foot = (
      <>
        <FullMsgBtn c={a.c} />
        <Btn className="insp-btn insp-quiet" label={`Go to card ${cardLabel(a.c)} in Needs you`} onClick={() => goTo(a.c.id)}>
          {`Go to card ${a.c.id}`}
        </Btn>
      </>
    );
    return (
      <li className="insp-card-li insp-init-ask" data-ask-item={a.c.id} data-gone={k.gone ? "" : undefined}>
        <Held gone={k.gone} said={`${a.c.id} for ${ref} is no longer waiting.`} env={env}>
          <DecisionCard c={a.c} standalone within refSlot={refEl} footerSlot={foot} ctx={env.ctx} goCard={goTo} say={env.say} />
        </Held>
      </li>
    );
  }
  return (
    <li className="insp-card insp-snoozed-card" data-ask-item={a.c.id} data-snoozed="" data-gone={k.gone ? "" : undefined}>
      <Held gone={k.gone} said={`${a.c.id} for ${ref} is no longer waiting.`} env={env}>
        <span className="insp-cask">
          <Mark state="wait" word="snoozed" pill />
          {thread ? (
            <Btn className="insp-link insp-zk" label={`Inspect ${ref}`} onClick={() => env.go({ kind: "ticket", key: thread, worker: null, card: a.c.id })}>
              {ref}
            </Btn>
          ) : node ? (
            <Btn className="insp-link insp-zk" label={`Inspect ${ref}`} onClick={() => env.go(graphTarget(node, env.ctx))}>
              {ref}
            </Btn>
          ) : (
            <span className="insp-zk">{ref}</span>
          )}
        </span>
        <span className="insp-dq">{v.ask.ask}</span>
        {wakes || a.c.readyWhen ? <span className="insp-meta">{[wakes, a.c.readyWhen ? `ready when ${a.c.readyWhen}` : ""].filter(Boolean).join(" · ")}</span> : null}
        <span className="insp-cacts">
          <Btn className="insp-btn insp-quiet" label={`Go to card ${cardLabel(a.c)} in Needs you`} onClick={() => goTo(a.c.id)}>
            {`Go to card ${a.c.id}`}
          </Btn>
        </span>
      </Held>
    </li>
  );
}


function InitBody({ hit, env }: { hit: Hit & { kind: "init" }; env: Env }) {
  const { ctx } = env;
  const g = hit.g;
  const graphStale = useBoard((s) => s.flow.error !== null || s.flow.data?.stale === true);
  const x = initRowOf(hit, ctx);
  const launch = new Map(g.rows.map((r) => [r.key, r.t.thread ? "" : `~${r.t.launchId ?? ""}`]));
  const askKey = new Map([...ctx.d.attention.open, ...g.rows.flatMap((r) => [...r.cards, ...r.pending, ...r.snoozed])].map((c) => [c.id, cardKey(c)]));
  const asks = useHeld(g.id, x ? initAsks(g, x, ctx) : [], (a) => cardKey(a.c));
  const inv = useHeld(g.id, initInvestigations(g, ctx, graphStale), (i) => `${i.key}>${i.thread ?? i.pending ?? ""}@${i.worker ?? ""}#${(i.ask && askKey.get(i.ask)) ?? i.ask ?? ""}${launch.get(i.pending ?? "") ?? ""}`);
  const tix = useHeld(g.id, zoomTickets(g, ctx), (it) => (it.sub ? `sub:${it.sub.ref}` : it.r.key));
  const prs = useHeld(g.id, zoomPrs(g, ctx), (r) => `${r.key}>${r.t.thread ?? r.t.label ?? ""}@${r.w ? (r.w.thread ?? r.w.label ?? "") : ""}`);
  if (!x) return null;
  const chains = blockerChains(g, ctx);
  const blog = backlogOf(g, ctx);
  const name = refNamer([
    ...g.rows.map((r) => ticketRef(r.t)),
    ...tix.flatMap((k) => (k.x.r ? [ticketRef(k.x.r.t)] : [])),
    ...asks.map((k) => k.x.ref),
    ...prs.flatMap((k) => (k.x.pr ? [prPathRef(k.x.pr)] : [])),
    ...(blog ?? []).flatMap((b) => b.ids),
  ]);
  const invWork = (i: Investigation) => {
    const r = g.rows.find((r) => (i.thread ? r.t.thread === i.thread : !!i.pending && i.pending === `pending:${r.t.label}`));
    const ref = r ? ticketRef(r.t) : "";
    const short = ref ? shortRef(ref) : "";
    return short && (i.work === short || i.work.startsWith(`${short} `)) ? name(ref) + i.work.slice(short.length) : i.work;
  };
  const due = asks.filter((k) => !k.gone && !k.x.snoozed).length;
  const later = asks.filter((k) => !k.gone && k.x.snoozed).length;
  const ticket = (r: { t: Ticket }, worker: string | null = null, pr: string | null = null): InspectTarget => ({ kind: "ticket", key: r.t.thread ?? "", worker, ...(pr ? { pr } : {}) });
  return (
    <>
      <div className="insp-init-hero">
        <p className="insp-zhead">
          <ProjectStatus x={x} />
          <span className="num">{slotsText(x)}</span>
        </p>
        {x.why ? <p className="insp-zwhy">{x.why}</p> : null}
        <Sec uid={env.uid} name="zprog" title={g.init?.runId ? "Run progress" : "Progress"}>
          <div className="insp-zprog">
            <ProgressMeter x={x} expanded />
          </div>
        </Sec>
      </div>
      {x.dependency ? (
        <Sec uid={env.uid} name="zdeps" title={graphStale ? "Last known dependencies" : "What’s blocking this"}>
          <p className="insp-meta">{x.dependency.issue.id} · {x.dependency.issue.title || x.name}</p>
          <ul className="insp-list">
            {x.dependency.requirements.map(requirement => {
              const { id } = requirement;
              const node = graphNode(ctx, id);
              const label = requirementLabel(requirement);
              return (
                <li key={id}>
                  {node ? <Btn className="insp-link" label={`Inspect dependency ${label}`} onClick={() => env.go(graphTarget(node, ctx))}>{label}</Btn> : label}
                </li>
              );
            })}
          </ul>
          {x.dependency.unlisted ? <p className="insp-meta">More dependencies are not listed.</p> : null}
        </Sec>
      ) : null}
      {asks.length ? (
        <Sec uid={env.uid} name="zasks" title="Needs you" n={[due ? `${due} due` : "", later ? `${later} snoozed` : ""].filter(Boolean).join(" · ")}>
          <ul className="insp-list insp-dc-list">
            {asks.map((k) => (
              <AskItem key={k.key} k={k} name={name} env={env} />
            ))}
          </ul>
        </Sec>
      ) : null}
      {inv.length ? (
        <Sec uid={env.uid} name="zinv" title="Needs investigation" n={inv.filter((k) => !k.gone).length}>
          <ul className="insp-zl">
            {inv.map((k) => {
              const i = k.x;
              const to = invTarget(i);
              const work = invWork(i);
              return (
                <li key={k.key} data-inv={i.key} data-gone={k.gone ? "" : undefined}>
                  <Held gone={k.gone} said={`${work} no longer needs investigation.`} env={env}>
                    <span className="insp-zinv">
                      <Mark state={INV_SHAPE[i.kind]} word={invWord(i)} />
                      <span className="insp-zt">{work + (i.impact ? ` · ${i.impact}` : "")}</span>
                    </span>
                    <span className="insp-zr">
                      {to.kind === "init" ? null : (
                        <Btn className="insp-btn insp-sm" label={`Inspect ${work}`} onClick={() => env.go(to)}>
                          Inspect
                        </Btn>
                      )}
                    </span>
                  </Held>
                </li>
              );
            })}
          </ul>
        </Sec>
      ) : null}
      {chains.length ? (
        <Sec uid={env.uid} name="chain" title="Blocker chain" n={chains.length}>
          <div className="insp-chains">
            {chains.map(({ r, rows, pr, ask, askWord }) => {
              const label = name(ticketRef(r.t));
              const direct = rows.filter((d) => d.direct);
              const adds = rows.filter((d) => !d.direct);
              return (
                <div key={r.key} className="insp-chain">
                  <p className="insp-ch1">
                    <b>{`${label} ${titleOf(r.t)}`}</b>
                    {pr ? (
                      <ExtLink className="insp-prl" href={pr.pr.url} label={`${prExact(pr.pr, name)} ${pr.said} for ${r.t.label}${forgeTag(pr.pr.url)}`}>
                        <Mark state={pr.mark} word={`${changeNum(pr.pr)} ${pr.word}`} pill />
                      </ExtLink>
                    ) : null}
                  </p>
                  {ask ? (
                    <p className="insp-chk">
                      <b>{`${askWord}: `}</b>
                      {ask}
                    </p>
                  ) : null}
                  <p className="insp-chk">
                    <b>{`Holds ${direct.length} direct: `}</b>
                    {direct.map((d) => shortRef(d.id) + (downWhere(d) ? ` (${downWhere(d)})` : "")).join(", ")}
                  </p>
                  <p className="insp-chk">
                    <b>{`${rows.length} transitive total`}</b>
                    {adds.length ? `: adds ${adds.map((d) => shortRef(d.id) + (d.via ? ` via ${shortRef(d.via)}` : "")).join(", ")}` : ""}
                  </p>
                  <div className="insp-chacts">
                    <Btn label={`Inspect ${label}`} onClick={() => env.go(ticket(r))}>
                      {`Inspect ${label}`}
                    </Btn>
                    {r.n ? <TraceBtn id={r.n.id} /> : null}
                  </div>
                </div>
              );
            })}
          </div>
        </Sec>
      ) : null}
      {tix.length ? (
        <Sec uid={env.uid} name="ztix" title="Open tickets" n={g.rows.length}>
          <ul className="insp-zl">
            {tix.map(({ key, x: it, gone }) => {
              if (it.sub) {
                return (
                  <li key={key} className="insp-child">
                    <span className="insp-zt">{`Nested sub-epic ${shortRef(it.sub.ref)}${it.sub.title ? `: ${it.sub.title}` : ""}`}</span>
                  </li>
                );
              }
              const ref = name(ticketRef(it.r.t));
              const step = stepOf(it.r.t);
              const note = noteOf(it.r.t);
              return (
                <li key={key} className={it.rel === "child" ? "insp-child" : it.rel === "nested" ? "insp-nested" : undefined} data-thread-item={it.r.t.thread ?? undefined} data-gone={gone ? "" : undefined}>
                  <Held gone={gone} said={`${ref} left the board.`} env={env}>
                    <Btn className="insp-zgo" onClick={() => env.go(ticket(it.r))}>
                      <span className="insp-zk">{ref}</span>
                      <span className="insp-zt">{titleOf(it.r.t)}</span>
                      {it.r.watcher ? <span className="insp-zw">epic watcher</span> : null}
                    </Btn>
                    <span className="insp-zr">
                      <Journey at={ticketStage(it.r.t)} tone={it.pill[0]} />
                      {step ? <span className="num">{step}</span> : null}
                      <Mark state={it.pill[0]} word={it.pill[1]} pill />
                    </span>
                    {note ? (
                      <p className="insp-znote" title={note.head}>
                        <b>{`${note.word}: `}</b>
                        {note.head}
                        {" · "}
                        <Age iso={note.iso} local={note.at} now={ctx.now} />
                      </p>
                    ) : null}
                  </Held>
                </li>
              );
            })}
          </ul>
        </Sec>
      ) : null}
      {prs.length ? (
        <Sec uid={env.uid} name="zprs" title="PR chain" n={prs.filter((k) => !k.gone).length}>
          <ul className="insp-zl insp-zpr-list">
            {prs.map(({ key, x: r, gone }) => {
              const src = r.w ?? r.t;
              const exact = r.pr ? prExact(r.pr, name) : "";
              const part = prPart(r);
              return (
                <li key={key} data-gone={gone ? "" : undefined}>
                  <Held gone={gone} said={`${exact || prTitle(r)} left the chain.`} env={env}>
                    <span className="insp-zpr">
                      {r.pr ? (
                        <ExtLink href={r.pr.url} label={`${exact}${forgeTag(r.pr.url)}`}>
                          {exact}
                        </ExtLink>
                      ) : (
                        <span>{exact}</span>
                      )}
                      <Btn className="insp-zgo" onClick={() => env.go(ticket(r, r.w ? (r.w.thread ?? r.w.label ?? null) : null, r.pr?.url ?? null))}>
                        <span className="insp-zt">{prTitle(r)}</span>
                      </Btn>
                    </span>
                    <span className="insp-zr insp-zpr-meta">
                      {part ? <span className="num">{part}</span> : null}
                      <span className="insp-zk">{name(ticketRef(r.t))}</span>
                      <Mark state={r.s.mark} word={cap(r.s.word)} pill />
                      <Age iso={src.upAt} local={src.lastUp} now={ctx.now} />
                    </span>
                  </Held>
                </li>
              );
            })}
          </ul>
        </Sec>
      ) : null}
      {blog?.length ? (
        <Sec uid={env.uid} name="blog" title="Backlog and done">
          <div className="insp-blog">
            {blog.map((b) => (
              <p key={b.word}>
                <b>{`${b.word} (${b.ids.length}): `}</b>
                {b.ids.map((id, i) => {
                  const n = graphNode(ctx, id);
                  return (
                    <span key={id}>
                      {i ? ", " : ""}
                      {n ? (
                        <Btn className="insp-link" label={`Inspect ${name(id)}${n.title ? `: ${n.title}` : ""}`} onClick={() => env.go(graphTarget(n, ctx))}>
                          {name(id)}
                        </Btn>
                      ) : (
                        name(id)
                      )}
                    </span>
                  );
                })}
              </p>
            ))}
          </div>
        </Sec>
      ) : null}
    </>
  );
}

function Crumb({ hit, env, onClose }: { hit: Hit; env: Env; onClose: () => void }) {
  const { origin } = useInspector();
  const source = origin?.kind === "init" && origin.includeRollup ? origin : null;
  const g = hitGroup(hit, env.ctx, source?.key);
  const item = hit.kind !== "init" ? hitLabel(hit) : "";
  const here = (text: string) => (
    <span aria-current="page" title={text}>
      {text}
    </span>
  );
  return (
    <nav className="insp-crumb" aria-label="Breadcrumb">
      <ol>
        <li>
          <Btn className="insp-link" onClick={onClose}>
            {hit.kind === "new" ? "Triage" : "Initiatives"}
          </Btn>
        </li>
        {g ? (
          <li>
            {item ? (
              <Btn className="insp-link" onClick={() => env.go(source?.key === g.id ? source : { kind: "init", key: g.id })}>
                {zoomName(g)}
              </Btn>
            ) : (
              here(zoomName(g))
            )}
          </li>
        ) : null}
        {item ? <li className={hit.kind === "ticket" && item !== hit.t.label ? undefined : "sr"}>{here(item)}</li> : null}
      </ol>
    </nav>
  );
}

function headParts(hit: Hit, sub: InspectTarget, ctx: Ctx): { id: string; tag: string; ids: ReturnType<typeof ticketIds> } {
  if (hit.kind === "init") {
    const x = initRowOf(hit, ctx);
    return { id: x ? x.meta || x.name : zoomName(hit.g), tag: x?.tag ?? "", ids: null };
  }
  if (hit.kind === "card") return { id: hit.c.label || `Card ${hit.c.id}`, tag: "", ids: null };
  if (hit.kind === "issue") return { id: hit.n.label || hit.n.id, tag: "", ids: null };
  if (hit.kind === "new") return { id: hit.i.label, tag: "", ids: null };
  const t = hit.t;
  const worker = sub.kind === "ticket" ? sub.worker : null;
  const fw = worker ? (((t.workers ?? []) as Worker[]).find((w) => workerKey(w) === worker) ?? null) : null;
  const ids = fw ? workerIds(fw) : ticketIds(t);
  const url = sub.kind === "ticket" ? sub.pr : null;
  const linked = livePr(ticketPr(t, fw, url));
  const extra = ids && {
    issue: ids.issue?.url === ticketIssueUrl(t) ? null : ids.issue,
    pr: url || ids.pr?.url === linked?.url ? null : ids.pr,
    parent: ids.parent,
  };
  return { id: t.label, tag: partTag(t, fw), ids: extra };
}

function openedSaid(hit: Hit, sub: InspectTarget, ctx: Ctx): string {
  if (hit.kind === "issue" && isPendingNode(hit.n) && hit.n.ticket) return `${hit.n.label || hit.n.id}: ${pendingSaid(hit.n.ticket)}`;
  return `${sub.kind === "init" ? "Initiative opened: " : "Details opened: "}${headOf(hit, ctx)}.`;
}

export function InspectorDrawer({ onGoToCard, docked = false, onLeave }: InspectorDrawerProps) {
  const { current, rose, inspect, close } = useInspector();
  const store = useBoardStore();
  const now = useNow(AGE_TICK_MS);
  const view = useDispatch(now);
  const tally = useNeedsTally();
  const needs = tally?.due ?? 0;
  const listed = needs + (tally?.pending ?? 0);
  const attention = useAttention();
  const filter = useBoardFilter();
  const awake = attention?.awake;
  const waiting = attention?.due.length ?? 0;
  const uid = useId();
  const titleId = `${uid}-title`;
  const [said, setSaid] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const [rc, setRc] = useState<Rc>({ sk: "", open: new Set(), peek: new Set() });
  const [, setMsgTick] = useState(0);
  const msgs = useRef(new Map<string, Msg>());
  const last = useRef<Shown | null>(null);
  const dropped = useRef("");
  const bound = useRef<{ key: string; launch: string } | null>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const wasOpen = useRef(false);
  const drawn = useRef<ReactElement<ComponentProps<"div">> | null>(null);
  const exits = useRef(0);
  const liveKey = useRef("");
  const lastNotice = useRef("");
  const dockedRef = useRef(docked);
  dockedRef.current = docked;

  const flowData = useBoard((s) => s.flow.data);
  const graphFx = useMemo(() => new FlowIndex(flowData), [flowData]);
  const ctx = useMemo(() => (view ? ctxOf(view.board, view.board.flow ? view.fx : graphFx, view.d, now, view) : null), [view, graphFx, now]);
  const was = current && last.current?.key === subjectKey(current) && dropped.current !== subjectKey(current) ? last.current.hit : null;
  const bind = current && bound.current?.key === subjectKey(current) ? bound.current.launch : null;
  const sub = current && ctx ? (joinedTarget(current, was, ctx, bind) ?? resolve(current, ctx)) : current;
  const fresh = sub ? targetKey(sub) : "";
  const found = sub && ctx ? find(sub, ctx) : null;
  const pend = found?.kind === "issue" && ctx ? pendingTicket(found.n, ctx) : null;
  const launch = found?.kind === "issue" && ctx ? ((pend ?? graphTicket(found.n, ctx))?.launchId ?? null) : null;
  const swapped = !!launch && !!sub && bound.current?.key === subjectKey(sub) && bound.current.launch !== launch;
  const live = swapped ? null : found;
  const shown: Shown | null = live && ctx && sub ? { key: subjectKey(sub), hit: live, ctx } : sub && last.current?.key === subjectKey(sub) ? last.current : null;
  const gone = !live && !!shown;
  const leftText = live && ctx && sub ? cardLeftSaid(sub, live, ctx) : "";
  const notice = gone && sub ? goneText(sub) : leftText;
  liveKey.current = fresh;

  useLayoutEffect(() => {
    const key = current ? subjectKey(current) : "";
    if (dropped.current !== key) dropped.current = "";
    if (bound.current?.key !== key) bound.current = null;
    if (shown && live) {
      last.current = shown;
      if (pend?.launchId && !bound.current) bound.current = { key, launch: pend.launchId };
    } else if (current && ctx) dropped.current = key;
  });

  useLayoutEffect(() => {
    if (current && sub && !sameTarget(current, sub)) inspect(sub, null);
  }, [current, sub, inspect]);

  useLayoutEffect(() => {
    if (current && ctx && sub && !shown) {
      close(false);
      setSaid(goneSaid(sub));
    }
  }, [current, ctx, sub, shown, close]);

  useEffect(() => {
    const was = lastNotice.current;
    lastNotice.current = notice;
    if (notice) setSaid(notice);
    else if (was) setSaid((s) => (s === was ? "" : s));
  }, [notice]);

  const shownHit = shown?.hit ?? null;
  const shownCtx = shown?.ctx ?? null;
  const opened = shownHit && shownCtx && sub ? openedSaid(shownHit, sub, shownCtx) : "";
  const leaving = useLeaving(!docked && !!current && !!sub && !!shownHit && !!shownCtx, dialog, { plays: !docked });

  useLayoutEffect(() => {
    if (leaving) exits.current += 1;
  }, [leaving]);

  useLayoutEffect(() => {
    if (!fresh || !opened) return;
    const from = rose.current;
    rose.current = null;
    const isPhoneSheet = !!document.querySelector(".phone-bar");
    if (from && dialog.current && !wasOpen.current && !dockedRef.current && !isPhoneSheet) {
      growFrom(dialog.current, from);
      if (body.current && !still() && typeof body.current.animate === "function") {
        body.current.animate(
          [{ opacity: 0, translate: "0 8px" }, { opacity: 0, offset: 0.2 }, { opacity: 1, translate: "0 0" }],
          timing("move"),
        );
      }
    } else if (from) settleIn(body.current);
    wasOpen.current = true;
    setErr(null);
    for (const [k, v] of msgs.current) if (v.state === "error") msgs.current.delete(k);
    if (body.current) body.current.scrollTop = 0;
    const a = document.activeElement;
    if (!dockedRef.current || !a || a === document.body || !!dialog.current?.contains(a)) title.current?.focus();
    dialog.current?.querySelector<HTMLElement>(".insp-w[data-inspected]")?.scrollIntoView?.({ block: "nearest" });
    setSaid(opened);
  }, [fresh]);

  const dueIds = (attention?.due ?? []).filter(filter.card).map((c) => c.id).join("\n");
  const seenDue = useRef(dueIds);
  useEffect(() => {
    const was = new Set(seenDue.current.split("\n"));
    seenDue.current = dueIds;
    const n = dueIds ? dueIds.split("\n").filter((k) => !was.has(k)).length : 0;
    if (current && !docked && n) setSaid(`Needs you ${needs}: ${n === 1 ? "a new ask is" : `${n} new asks are`} due.`);
  }, [dueIds, needs, current, docked]);

  useEffect(() => {
    if (current || !wasOpen.current) return;
    last.current = null;
    setErr(null);
    setSaid("Details closed.");
  }, [current]);

  useEffect(() => {
    if (!current && !leaving) wasOpen.current = false;
  }, [current, leaving]);

  useLayoutEffect(() => {
    const d = dialog.current;
    if (!d || docked || leaving) return;
    const a = document.activeElement;
    if (a?.closest("dialog[open]")) return;
    if (!a || a === document.body || !d.contains(a) || a.closest("[hidden]")) title.current?.focus();
  });

  useLayoutEffect(() => {
    if (!current || docked) return;
    const trap = (e: FocusEvent) => {
      const d = dialog.current;
      if (e.target instanceof Element && e.target.closest("dialog[open]")) return;
      if (d && e.target instanceof Node && !d.contains(e.target)) title.current?.focus();
    };
    document.addEventListener("focusin", trap);
    return () => document.removeEventListener("focusin", trap);
  }, [current, docked]);

  const handle = shownHit?.kind === "ticket" && isCut(shownHit.t.last as Last | null) ? ((shownHit.t.last as Last).handle ?? null) : null;

  useEffect(() => {
    if (!handle || msgs.current.has(handle)) return;
    const put = (v: Msg) => {
      msgs.current.set(handle, v);
      while (msgs.current.size > MSG_CAP) {
        const first = msgs.current.keys().next().value;
        if (first === undefined) break;
        msgs.current.delete(first);
      }
      setMsgTick((n) => n + 1);
    };
    const mine: Msg = { state: "loading" };
    put(mine);
    store.readMessage(handle).then(
      (m) => {
        if (msgs.current.get(handle) === mine) put(typeof m.body === "string" ? { state: "ok", body: m.body } : { state: "error", error: "no message body" });
      },
      (e: unknown) => {
        if (msgs.current.get(handle) === mine) put({ state: "error", error: errText(e) });
      },
    );
  }, [handle, store]);

  const go = useCallback((t: InspectTarget) => inspect(t, null), [inspect]);

  const act = useCallback(
    (action: TicketAction, label: string) => {
      const key = actionKey(action);
      const mine = liveKey.current;
      setBusy((b) => new Set(b).add(key));
      setErr(null);
      store
        .ticketAction(action)
        .then((r) => {
          if (action.kind !== "retry" && action.kind !== "drop") return;
          const failed = launchAgainFailed(action.label, r);
          if (failed) throw new Error(failed);
          setSaid(action.kind === "retry" ? `Launching ${action.label} again.` : `Dropped ${action.label}'s launch. Its slot is free.`);
        })
        .catch((e: unknown) => {
          const text = `${label}: ${errText(e) || "failed"}`;
          if (liveKey.current === mine) setErr(text);
          setSaid(text);
        })
        .finally(() =>
          setBusy((b) => {
            const next = new Set(b);
            next.delete(key);
            return next;
          }),
        );
    },
    [store],
  );

  const issueBusy = useBoard((s) => s.issueBusy);
  const issue = useCallback(
    (i: NewIssueView, step: IssueStep, label: string, confirm?: IssueLaunchConfirm) => {
      const mine = liveKey.current;
      setErr(null);
      store.issueAction(confirm ? { kind: step, id: i.id, confirm } : { kind: step, id: i.id }).then(
        () => setSaid(`${DONE_WORD[step]} ${i.label}.`),
        (e: unknown) => {
          const text = `${label}: ${errText(e) || "failed"}`;
          if (liveKey.current === mine) setErr(text);
          setSaid(text);
        },
      );
    },
    [store],
  );

  const goCard = useCallback(
    (id: string | null) => {
      if (!dockedRef.current) close(false);
      onGoToCard(id);
    },
    [close, onGoToCard],
  );

  const cur: Rc = rc.sk === fresh ? rc : { sk: fresh, open: new Set(), peek: new Set() };
  const dis: Disclosure = {
    open: (k) => cur.open.has(k),
    peek: (k) => cur.peek.has(k),
    flip: (set, k) =>
      setRc((prev) => {
        const base = prev.sk === fresh ? prev : { sk: fresh, open: new Set<string>(), peek: new Set<string>() };
        const next = new Set(base[set]);
        if (!next.delete(k)) next.add(k);
        return { ...base, [set]: next };
      }),
  };

  const layers = (panel: ReactElement | null) => (
    <Leaving.Provider value={leaving}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {panel && !docked ? <div className="insp-scrim" aria-hidden="true" {...(leaving ? LEAVING : null)} onClick={() => close(true)} /> : null}
      {panel}
    </Leaving.Provider>
  );

  const cardId = sub?.kind === "card" ? sub.key : sub?.kind === "ticket" ? sub.card : null;
  const hidden = !!cardId && !!awake?.some((c) => (sub?.kind === "ticket" ? isTargetCard(sub, c) && c.ticket === sub.key : c.id === cardId));
  const queueText = waiting > 0 ? "No card in Needs you matches the filter." : "Nothing needs you right now.";
  const quiet = !tally ? "" : !tally.live ? "Board offline" : tally.hidden ? `${tally.hidden} due, hidden by the filter` : `Nothing due${tally.snoozed ? ` · ${tally.snoozed} snoozed` : ""}`;
  const leave = onLeave ?? (() => close(true));
  const dismiss = docked
    ? () => {
        close(false);
        requestAnimationFrame(() => dialog.current?.querySelector<HTMLElement>(".insp-leave")?.focus());
      }
    : () => close(true);
  const leaveBtn = (
    <button type="button" className="insp-btn insp-leave" title="Back to the overview (Esc)" onClick={leave}>
      Back to overview
    </button>
  );

  if (!current || !sub || !shownHit || !shownCtx || (docked && listed === 0 && !gone && hidden)) {
    if (!leaving) drawn.current = null;
    if (!docked) return layers(drawn.current && cloneElement(drawn.current, LEAVING));
    return layers(
      <div
        ref={dialog}
        className="insp"
        role="region"
        aria-label="Details"
        data-docked=""
        data-empty=""
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.preventDefault();
          e.stopPropagation();
          leave();
        }}
      >
        <GoneContext.Provider key={exits.current} value={false}>
          <div className="insp-top">
            <p className="insp-crumb">Details</p>
            <div className="insp-tacts">{leaveBtn}</div>
          </div>
          <p className="insp-none">{needs > 0 ? "Pick a card in Needs you to see its details here." : queueText}</p>
        </GoneContext.Provider>
      </div>,
    );
  }

  const env: Env = { uid, ctx: shownCtx, dis, busy, go, act, issue, issueBusy, goCard, msg: (h) => msgs.current.get(h), say: setSaid };
  const head = headParts(shownHit, sub, shownCtx);
  const heading = headOf(shownHit, shownCtx);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (docked) leave();
      else close(true);
      return;
    }
    if (docked || e.key !== "Tab" || !dialog.current) return;
    const list = [...dialog.current.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => !el.closest("[hidden]"));
    const firstEl = list[0];
    const lastEl = list[list.length - 1];
    if (!firstEl || !lastEl) return;
    const a = document.activeElement;
    if (e.shiftKey && (a === firstEl || a === title.current)) {
      e.preventDefault();
      lastEl.focus();
    } else if (!e.shiftKey && a === lastEl) {
      e.preventDefault();
      firstEl.focus();
    }
  };

  const ticketMeta =
    shownHit.kind === "ticket"
      ? (() => {
          const pl = placeOf(shownHit.t.repo, shownHit.t.project);
          const gn = flowNodeOf(shownHit, shownCtx);
          const ms = gn?.milestone?.title ? gn.milestone : null;
          return { pl, priority: gn?.priority ?? null, ms };
        })()
      : null;

  drawn.current = (
    <div
      ref={dialog}
      className="insp"
      role={docked ? "region" : "dialog"}
      aria-modal={docked ? undefined : "true"}
      aria-labelledby={titleId}
      data-docked={docked ? "" : undefined}
      data-kind={sub.kind}
      data-gone={gone ? "" : undefined}
      onKeyDown={onKey}
    >
      <GoneContext.Provider key={exits.current} value={gone}>
        <div className="insp-top">
          <Crumb hit={shownHit} env={env} onClose={dismiss} />
          <div className="insp-tacts">
            {docked ? (
              leaveBtn
            ) : needs > 0 ? (
              <GoneContext.Provider value={false}>
                <Btn className="insp-btn insp-need" label={`Go to Needs you, ${needs} ${needs === 1 ? "card" : "cards"}`} onClick={() => goCard(null)}>
                  {`Needs you ${needs}`}
                </Btn>
              </GoneContext.Provider>
            ) : quiet ? (
              <span className="insp-needq" data-needs="quiet">
                {quiet}
              </span>
            ) : null}
            {docked ? null : (
              <button type="button" className="insp-btn" aria-label="Close details" title="Close details (Esc)" onClick={() => close(true)}>
                Close
              </button>
            )}
          </div>
        </div>
        <div className="insp-head">
          <p className="insp-id">
            <span className="insp-chip" title={head.id}>
              {head.id}
            </span>
            {head.tag ? <span className="insp-tag">{head.tag}</span> : null}
            <IdChips ids={head.ids} owner={head.id} repo={shownHit.kind === "ticket" ? shownHit.t.repo : null} />
            {ticketMeta ? (
              <span className="insp-facts">
                {ticketMeta.pl.repo ? (
                  <span className="insp-fact" title={`Repository ${ticketMeta.pl.repo}`}>
                    {ticketMeta.pl.repo}
                  </span>
                ) : null}
                {ticketMeta.pl.project ? (
                  <span className="insp-fact" title={`Project ${ticketMeta.pl.project}`}>
                    {ticketMeta.pl.project}
                  </span>
                ) : null}
                {ticketMeta.priority ? (
                  <span className="insp-fact" title="Priority from its priority: label">
                    {`priority: ${ticketMeta.priority}`}
                  </span>
                ) : null}
                {ticketMeta.ms ? (
                  <span className="insp-fact" title={`Milestone ${ticketMeta.ms.title}${ticketMeta.ms.dueOn ? `, due ${ticketMeta.ms.dueOn.slice(0, 10)}` : ""}`}>
                    {ticketMeta.ms.title}
                  </span>
                ) : null}
              </span>
            ) : null}
          </p>
          <h2 id={titleId} ref={title} tabIndex={-1}>
            {heading}
          </h2>
          {shownHit.kind === "ticket" && sub.kind === "ticket" ? (
            <TicketHead t={shownHit.t} settled={shownHit.settled} sub={sub} env={env} />
          ) : null}
        </div>
        <div ref={body} className="insp-body">
          {gone ? (
            <p className="insp-gone">{notice}</p>
          ) : null}
          {shownHit.kind === "init" ? (
            <InitBody hit={shownHit} env={env} />
          ) : shownHit.kind === "ticket" && sub.kind === "ticket" ? (
            <TicketBody t={shownHit.t} settled={shownHit.settled} sub={sub} left={leftText} env={env} />
          ) : shownHit.kind === "card" ? (
            <CardBody c={shownHit.c} env={env} />
          ) : shownHit.kind === "issue" ? (
            <IssueBody n={shownHit.n} env={env} />
          ) : shownHit.kind === "new" ? (
            <NewBody i={shownHit.i} env={env} />
          ) : null}
        </div>
        {docked ? <p className="insp-queue">{needs === 0 ? queueText : ""}</p> : null}
        {err ? (
          <div className="insp-err" role="alert">
            <span>{err}</span>
            <button type="button" className="insp-btn insp-quiet" onClick={() => setErr(null)}>
              Close
            </button>
          </div>
        ) : null}
      </GoneContext.Provider>
    </div>
  );
  return layers(drawn.current);
}
