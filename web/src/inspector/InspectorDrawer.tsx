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
import { pendingActs, prChip, WORDS } from "../panes/issues";
import { prChecks, ticketStage } from "../panes/journey";
import { Journey } from "../panes/Journey";
import { Mark } from "../panes/Mark";
import { Markdown } from "../panes/Markdown";
import { RefTime } from "../panes/RefChip";
import { useAttention, wakeAt } from "../panes/attention";
import { SplitSummary } from "../panes/SplitSummary";
import { mdBlocks } from "../panes/markdown";
import { DONE_WORD, statusOf } from "../panes/newIssues";
import { INV_SHAPE, invTarget, invWord, requirementLabel, type Investigation, type Kept } from "../panes/initiatives";
import { age, FlowIndex, safeUrl, shortRef } from "../panes/needs";
import { wakeText } from "../panes/snooze";
import { ProgressMeter } from "../panes/ProgressMeter";
import { ProjectStatus } from "../panes/ProjectStatus";
import { livePr, prTitle, shortLabel } from "../panes/prs";
import { titleOf, workerState, type PlanBrief, type Ticket } from "../panes/tickets";
import { useDispatch } from "../panes/useDispatch";
import { useBoard, useBoardStore } from "../store/react";
import type { TicketAction } from "../store/store";
import {
  backlogOf,
  blockerChains,
  cardCoversCiFailure,
  cardLabel,
  cardView,
  cardLeftSaid,
  ctxOf,
  isTargetCard,
  downRows,
  downWhere,
  externalThreads,
  find,
  flowNodeOf,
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
  openTicketPrs,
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
  ticketRoute,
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
  type InitAskItem,
  type Ctx,
  type Hit,
  type Last,
  type Worker,
} from "./model";
import { epicRef } from "../graph/model";
import { useTraceOnGraph } from "../graph/trace";
import { DecisionCard, FullMsgBtn } from "./DecisionPanel";
import { IssueDetailBody, LinksAndSettings, NewReportBody, RunBtn, TraceBtn as IssueTraceBtn, type PanelEnv } from "./IssuePanels";
import { Btn, ExtLink, GoneContext, IdChips, PrPill, RcPanel, RefuseContext, Sec, T3Link, type Disclosure } from "./parts";
import { RouteView } from "./StoryTrack";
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
const CREW_PREVIEW = 5;

const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Env extends PanelEnv {
  dis: Disclosure;
  busy: ReadonlySet<string>;
  act(action: TicketAction, said: string): void;
  goCard(id: string): void;
  msg(handle: string): Msg | undefined;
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

function HeadBar({ hit, sub, env }: { hit: Hit; sub: InspectTarget; env: Env }) {
  const { ctx } = env;
  if (hit.kind === "ticket" && sub.kind === "ticket") {
    const { t, settled } = hit;
    const cards = ticketCards(t, ctx, settled);
    const workers = sortedWorkers(t, cards);
    const fw = sub.worker ? (workers.find((w) => workerKey(w) === sub.worker) ?? null) : null;
    const pr = ticketPr(t, fw, sub.pr);
    const prl = livePr(pr);
    const openPrs = openTicketPrs(t, fw, sub.pr);
    const prButtons = openPrs.length ? openPrs.slice(0, 3) : prl ? [prl] : [];
    const journey = ticketJourney(t, cards, settled, pr, ctx.now);
    const ext = !settled && !t.done && !!t.thread && externalThreads(ctx).has(t.thread);
    const paused = !settled && !t.done && !!t.paused;
    const ageText = journey.ageIso && Date.parse(journey.ageIso) ? age(journey.ageIso, ctx.now) : (journey.ageLocal ?? "");
    const gh = ticketIssueUrl(t);
    const link = safeUrl(t.link);
    const hasStatus = cards.length === 0 || paused || ext;
    return (
      <div className="insp-head-bar">
        <div className="insp-head-status" aria-hidden={!hasStatus || undefined}>
          {hasStatus ? (
            <>
              <div className="insp-pills">
                {cards.length > 0 ? null : <Mark state={journey.tone} word={journey.word} mins={journey.mins} pill />}
                {paused ? <Mark state="pause" word="paused" pill /> : null}
                {ext ? (
                  <span title={EXTERNAL_TIP}>
                    <Mark state="external" word="external" pill />
                  </span>
                ) : null}
              </div>
              {ageText && cards.length === 0 ? (
                <span className="insp-journey-age num">
                  {journey.silent ? <span className="insp-silent">silent</span> : null}
                  <span>{ageText}</span>
                </span>
              ) : null}
            </>
          ) : null}
        </div>
        <div className="insp-acts insp-head-acts" role="group" aria-label="Actions">
          {gh ? <IssueLink href={gh} label={t.label} tracker={t.tracker} /> : null}
          {prButtons.map((p) => (
            <ExtLink key={p.url} className="insp-btn" href={p.url} label={`Open ${changeRef(p)} for ${t.label} ${onForge(p.url)}`} title={`${changeRef(p)} ${onForge(p.url)}`}>
              {changeRef(p) + forgeTag(p.url)}
              <Icon name="open" small />
            </ExtLink>
          ))}
          {link ? (
            <T3Link className="insp-btn" href={link} label={`Open the T3 thread for ${t.label}`}>
              T3 thread
              <Icon name="open" small />
            </T3Link>
          ) : null}
          {!settled && !t.done && t.thread && t.joined !== false ? <PauseBtn thread={t.thread} paused={!!t.paused} label={t.label} env={env} /> : null}
          {!settled ? <LaunchBtns t={t} label={t.label} env={env} /> : null}
          {settled && t.thread ? <ActBtn action={{ kind: "restore", thread: t.thread }} text="Restore" label={`Restore ${t.label}`} env={env} /> : null}
        </div>
      </div>
    );
  }
  if (hit.kind === "issue") {
    const n = hit.n;
    const [mk, word] = graphState(n, ctx);
    const ext = n.external && mk !== "external";
    const label = n.label || n.id;
    const pt = pendingTicket(n, ctx);
    const gh = safeUrl(n.url);
    const t3 = safeUrl(n.ticket?.link);
    const ep = epicRef(n, (id) => graphNode(ctx, id), !!ctx.fx.view?.enabled);
    const inGraph = !n.id.startsWith("pending:") && !n.id.startsWith("t:");
    return (
      <div className="insp-head-bar">
        <div className="insp-head-status">
          <div className="insp-pills">
            <Mark state={mk} word={word} pill />
            {ext ? (
              <span title={EXTERNAL_TIP}>
                <Mark state="external" word="external" pill />
              </span>
            ) : null}
          </div>
        </div>
        <div className="insp-acts insp-head-acts" role="group" aria-label="Actions">
          {gh ? <IssueLink href={gh} label={label} /> : null}
          {pt ? <LaunchBtns t={pt} label={label} env={env} /> : null}
          {t3 ? (
            <T3Link className="insp-btn" href={t3} label={`Open the T3 thread for ${label}`}>
              T3 thread
              <Icon name="open" small />
            </T3Link>
          ) : null}
          {ep ? <RunBtn epic={ep} label={label} /> : null}
          {inGraph ? <IssueTraceBtn id={n.id} /> : null}
        </div>
      </div>
    );
  }
  if (hit.kind === "new") {
    const st = statusOf(hit.i);
    if (st.word === "open" && !hit.i.dismissed) return null;
    return (
      <div className="insp-status-row">
        <div className="insp-pills">
          <Mark state={st.mark} word={st.word} pill />
        </div>
      </div>
    );
  }
  return null;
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

function CrewList({
  workers,
  t,
  cards,
  focusedKey,
  env,
}: {
  workers: readonly Worker[];
  t: Ticket;
  cards: readonly PlacedCard[];
  focusedKey: string | null;
  env: Env;
}) {
  const [showAll, setShowAll] = useState(false);
  const moreId = useId();
  if (!workers.length) return null;

  const ordered = focusedKey
    ? [...workers].sort((a, b) => Number(workerKey(b) === focusedKey) - Number(workerKey(a) === focusedKey))
    : workers;
  const overflow = ordered.length > CREW_PREVIEW;
  const visible = overflow && !showAll ? ordered.slice(0, CREW_PREVIEW) : ordered;
  const hiddenCount = ordered.length - CREW_PREVIEW;

  const alertTally = useMemo(() => {
    if (ordered.length <= 1) return "";
    let failed = 0;
    let needed = 0;
    let paused = 0;
    for (const w of ordered) {
      const st = workerState(w, cards);
      if (st === "fail") failed += 1;
      else if (st === "need") needed += 1;
      else if (st === "pause") paused += 1;
    }
    return [failed ? `${failed} failed` : "", needed ? `${needed} needs you` : "", paused ? `${paused} paused` : ""].filter(Boolean).join(" · ");
  }, [ordered, cards]);

  return (
    <div className="insp-stop-crew" role="region" aria-label={`Workers ${ordered.length}`}>
      {ordered.length > 1 ? (
        <div className="insp-crew-h">
          <span>{`Workers (${ordered.length})`}</span>
          {alertTally ? <span className="insp-crew-tally num">{alertTally}</span> : null}
        </div>
      ) : null}
      <ul className="insp-list insp-crew" id={moreId}>
        {visible.map((w, i) => (
          <WorkerItem
            key={workerKey(w) || i}
            w={w}
            t={t}
            cards={cards}
            inspected={!!focusedKey && focusedKey === workerKey(w)}
            alone={ordered.length === 1}
            panel={`${env.uid}-rc-w${i}`}
            env={env}
          />
        ))}
      </ul>
      {overflow ? (
        <button type="button" className="insp-crew-more" aria-expanded={showAll} aria-controls={moreId} onClick={() => setShowAll((v) => !v)}>
          {showAll ? "Show fewer workers" : `Show ${hiddenCount} more ${hiddenCount === 1 ? "worker" : "workers"}`}
        </button>
      ) : null}
    </div>
  );
}

function TicketBody({ t, settled, sub, left, env }: { t: Ticket; settled: boolean; sub: InspectTarget & { kind: "ticket" }; left: string; env: Env }) {
  const { ctx } = env;
  const cards = ticketCards(t, ctx, settled);
  const askSlot = useHeldHeight(cards.length > 0, !!left);
  const workers = sortedWorkers(t, cards);
  const fw = sub.worker ? (workers.find((w) => workerKey(w) === sub.worker) ?? null) : null;
  const pr = ticketPr(t, fw, sub.pr);
  const openPrs = openTicketPrs(t, fw, sub.pr);
  const journey = ticketJourney(t, cards, settled, pr, ctx.now);
  const headerAge = cards.length === 0 ? (journey.ageIso && Date.parse(journey.ageIso) ? age(journey.ageIso, ctx.now) : (journey.ageLocal ?? "")) : "";
  const story = ticketStory(t, cards, settled, ctx);
  const gn = flowNodeOf({ kind: "ticket", t, settled }, ctx);
  const route = ticketRoute(t, cards, settled, story, gn, fw, sub.pr, ctx);
  const prl = livePr(pr);
  const last = t.last as Last | null | undefined;
  const latest = (t.latest && t.latest !== t.last ? t.latest : null) as Last | null;
  const primaryMsg = latest?.head ? latest : last;
  const cut = isCut(primaryMsg);
  const handle = cut ? (primaryMsg?.handle ?? null) : null;
  const grp = hitGroup({ kind: "ticket", t, settled }, ctx);
  const grpRow = grp ? initRowOf({ kind: "init", g: grp }, ctx) : null;

  const primaryAge = primaryMsg ? (primaryMsg.iso && Date.parse(primaryMsg.iso) ? age(primaryMsg.iso, ctx.now) : (primaryMsg.at ?? "")) : "";
  const entryAge = story.entries[0] ? (story.entries[0].iso && Date.parse(story.entries[0].iso) ? age(story.entries[0].iso, ctx.now) : (story.entries[0].local ?? "")) : "";

  const latestLabel = primaryMsg
    ? (LAST_WORD[primaryMsg.kind ?? ""] ?? "Latest note")
    : story.entries[0]?.text
      ? "Latest report"
      : undefined;

  const latestBody = primaryMsg ? (
    <MsgBody head={primaryMsg.head ?? ""} handle={handle} at={primaryMsg.iso} env={env} />
  ) : story.entries[0]?.text ? (
    <MsgBody head={story.entries[0].text} handle={null} at={story.entries[0].iso} env={env} />
  ) : null;

  const workerPrUrls = new Set(workers.map((w) => livePr(w.pr)?.url).filter((u): u is string => !!u));
  const showExtraPr = !!prl && !workerPrUrls.has(prl.url) && !(t.done && latestBody);
  const shownPillWords = new Set<string>();
  const recordPrPill = (p: Ticket["pr"]) => {
    const lp = livePr(p);
    if (!lp) return;
    if (requestedChanges(lp)) shownPillWords.add("Changes requested");
    const ch = prChip(lp);
    if (ch?.word === "draft") shownPillWords.add("Draft");
    if (ch?.word === "CI failing") shownPillWords.add("Checks failing");
    if (ch?.word === "CI") shownPillWords.add("Checks running");
  };
  for (const w of workers) recordPrPill(w.pr);
  if (showExtraPr) recordPrPill(pr);
  const extraChecks = cards.length > 0 || !pr || t.done ? [] : prChecks(pr).filter(([, word]) => !shownPillWords.has(word));

  const latestMeta = primaryMsg ? (
    <Meta
      parts={[
        primaryMsg.kind && primaryMsg.kind !== "note"
          ? (LAST_WORD[primaryMsg.kind] ?? primaryMsg.kind) +
            (primaryMsg.kind === "gate" && (primaryMsg.dismissed || primaryMsg.answered) ? (primaryMsg.dismissed ? ", dismissed" : ", answered") : "")
          : null,
        primaryAge && primaryAge !== headerAge ? <Age key="a" iso={primaryMsg.iso} local={primaryMsg.at} now={ctx.now} /> : null,
        msgSaid(handle ? env.msg(handle) : undefined),
      ]}
    />
  ) : story.entries[0] && (latestBody || cards.length === 0) ? (
    <Meta
      parts={[
        t.done && latestBody
          ? null
          : story.entries[0].text && story.entries[0].text.toLowerCase().startsWith(story.entries[0].stage.toLowerCase())
            ? null
            : story.entries[0].stage,
        entryAge && entryAge !== headerAge ? <Age key="a" iso={story.entries[0].iso} local={story.entries[0].local} now={ctx.now} /> : null,
        t.activeSlots && t.activeSlots > 1 ? `${t.activeSlots} slots` : null,
      ]}
    />
  ) : null;

  const extraPrSlot = showExtraPr ? (
    <>
      <PrPill pr={pr} owner={t.label} scope="top" panel={`${env.uid}-rc-top`} dis={env.dis} />
      <RcPanel pr={pr} scope="top" id={`${env.uid}-rc-top`} dis={env.dis} />
    </>
  ) : null;

  const crewSlot = <CrewList workers={workers} t={t} cards={cards} focusedKey={sub.worker ?? null} env={env} />;

  const sparseHint =
    !workers.length && !prl && !settled && !t.done && !latestBody && !latestMeta && !route.waitingOn.length
      ? "No active worker or PR open yet."
      : undefined;

  const settleSlot = !settled && t.done && t.thread ? <ActBtn action={{ kind: "settle", thread: t.thread }} text="Settle" label={`Settle ${t.label}`} env={env} /> : null;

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

      <RouteView
        key={t.thread || t.label}
        route={route}
        story={story}
        openPrs={openPrs}
        now={ctx.now}
        hasDecision={cards.length > 0}
        latestLabel={latestLabel}
        latestBody={latestBody}
        latestMeta={latestMeta}
        crewSlot={crewSlot}
        extraPrSlot={extraPrSlot}
        extraChecks={extraChecks}
        sparseHint={sparseHint}
        actionSlot={settleSlot}
      />

      {t.plan?.id || cards.some((c) => c.plan) ? <PlanSec brief={t.plan?.id ? t.plan : null} cards={cards} label={t.label} env={env} /> : null}

      {!cards.length && grp && grpRow ? (
        <div className="insp-ctx-bar">
          <Btn className="insp-link insp-ctx-name" label={`Inspect initiative ${zoomName(grp)}`} onClick={() => env.go({ kind: "init", key: grp.id })}>
            {zoomName(grp)}
          </Btn>
          <ProgressMeter x={grpRow} />
        </div>
      ) : null}

      {gn ? (
        <LinksAndSettings n={gn} env={env} showOptIn={!settled} />
      ) : (
        <DownSec n={nodeOfHit({ kind: "ticket", t, settled }, ctx)} env={env} />
      )}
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
  const lp = livePr(w.pr);
  const quietFailPr = !!lp && !requestedChanges(lp) && prChip(lp)?.word === "CI failing" && cardCoversCiFailure(cards, lp.number);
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
        {quietFailPr ? (
          <ExtLink className="insp-chip insp-stage-prl" href={lp.url} label={`Open ${changeRef(lp)} for ${w.label ?? name} ${onForge(lp.url)}`}>
            {changeNum(lp)}
          </ExtLink>
        ) : (
          <PrPill pr={w.pr} owner={w.label ?? name} scope={scope} panel={panel} dis={env.dis} />
        )}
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

function TraceBtn({ id }: { id: string }) {
  const trace = useTraceOnGraph();
  return (
    <Btn label={`Trace ${shortRef(id)} on the dependency graph`} onClick={() => trace(id)}>
      Trace on Graph
    </Btn>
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
            {x.dependency.requirements.map((requirement) => {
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
  return { id: t.label, tag: fw ? partTag(t, fw) : "", ids: extra };
}

function openedSaid(hit: Hit, sub: InspectTarget, ctx: Ctx): string {
  if (hit.kind === "issue" && isPendingNode(hit.n) && hit.n.ticket) return `${hit.n.label || hit.n.id}: ${pendingSaid(hit.n.ticket)}`;
  return `${sub.kind === "init" ? "Initiative opened: " : "Details opened: "}${headOf(hit, ctx)}.`;
}

function headMetaFacts(hit: Hit, ctx: Ctx): { repo: string; project: string; priority: string | null; ms: GraphNode["milestone"]; ageText: string } {
  if (hit.kind === "ticket") {
    const pl = placeOf(hit.t.repo, hit.t.project);
    const gn = flowNodeOf(hit, ctx);
    const ms = gn?.milestone?.title ? gn.milestone : null;
    return { repo: pl.repo, project: pl.project, priority: gn?.priority ?? null, ms, ageText: "" };
  }
  if (hit.kind === "issue") {
    const pt = pendingTicket(hit.n, ctx);
    const pl = placeOf(hit.n.repo || pt?.repo || "", pt?.project);
    const ms = hit.n.milestone?.title ? hit.n.milestone : null;
    return { repo: pl.repo, project: pl.project, priority: hit.n.priority ?? null, ms, ageText: "" };
  }
  if (hit.kind === "new") {
    return { repo: hit.i.repo || "", project: "", priority: null, ms: null, ageText: "" };
  }
  if (hit.kind === "card") {
    const pl = placeOf(hit.c.repo, hit.c.project);
    return { repo: pl.repo, project: pl.project, priority: null, ms: null, ageText: "" };
  }
  return { repo: "", project: "", priority: null, ms: null, ageText: "" };
}

export function InspectorDrawer({ onGoToCard, docked = false, onLeave }: InspectorDrawerProps) {
  const { current, fromOpener, inspect, close } = useInspector();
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
    const wasMsg = lastNotice.current;
    lastNotice.current = notice;
    if (notice) setSaid(notice);
    else if (wasMsg) setSaid((s) => (s === wasMsg ? "" : s));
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
    const settle = fromOpener.current && (wasOpen.current || dockedRef.current || document.querySelector(".phone-bar"));
    fromOpener.current = false;
    if (settle && !still() && typeof body.current?.animate === "function") {
      body.current.animate([{ opacity: 0, translate: "0 10px" }, { opacity: 1, translate: "0 0" }], timing("move"));
    }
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
    const prevDue = new Set(seenDue.current.split("\n"));
    seenDue.current = dueIds;
    const n = dueIds ? dueIds.split("\n").filter((k) => !prevDue.has(k)).length : 0;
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

  const primaryLast = shownHit?.kind === "ticket" ? (((shownHit.t.latest as Last | null)?.head ? shownHit.t.latest : shownHit.t.last) as Last | null) : null;
  const handle = primaryLast && isCut(primaryLast) ? (primaryLast.handle ?? null) : null;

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
  const facts = headMetaFacts(shownHit, shownCtx);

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
            {facts.repo || facts.project || facts.priority || facts.ms || facts.ageText ? (
              <span className="insp-facts">
                {facts.repo ? (
                  <span className="insp-fact" title={`Repository ${facts.repo}`}>
                    {facts.repo}
                  </span>
                ) : null}
                {facts.project ? (
                  <span className="insp-fact" title={`Project ${facts.project}`}>
                    {facts.project}
                  </span>
                ) : null}
                {facts.priority ? (
                  <span className="insp-fact" title="Priority from its priority: label">
                    {`priority: ${facts.priority}`}
                  </span>
                ) : null}
                {facts.ms ? (
                  <span className="insp-fact" title={`Milestone ${facts.ms.title}${facts.ms.dueOn ? `, due ${facts.ms.dueOn.slice(0, 10)}` : ""}`}>
                    {facts.ms.title}
                  </span>
                ) : null}
                {facts.ageText ? <span className="insp-fact num">{facts.ageText}</span> : null}
              </span>
            ) : null}
          </p>
          <h2 id={titleId} ref={title} tabIndex={-1}>
            {heading}
          </h2>
          <HeadBar hit={shownHit} sub={sub} env={env} />
        </div>
        <div ref={body} className="insp-body">
          {gone ? <p className="insp-gone">{notice}</p> : null}
          {shownHit.kind === "init" ? (
            <InitBody hit={shownHit} env={env} />
          ) : shownHit.kind === "ticket" && sub.kind === "ticket" ? (
            <TicketBody t={shownHit.t} settled={shownHit.settled} sub={sub} left={leftText} env={env} />
          ) : shownHit.kind === "card" ? (
            <CardBody c={shownHit.c} env={env} />
          ) : shownHit.kind === "issue" ? (
            <IssueDetailBody n={shownHit.n} env={env} />
          ) : shownHit.kind === "new" ? (
            <NewReportBody
              i={shownHit.i}
              env={env}
              issueLink={safeUrl(shownHit.i.url) ? <IssueLink href={safeUrl(shownHit.i.url)!} label={shownHit.i.label} /> : null}
            />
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
