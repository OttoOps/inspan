import { Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { PhoneTabsContext } from "../layout/context";
import { Glide } from "../layout/glide";
import { useSlotRoom } from "../layout/paneSlot";
import { useOptionalComposer } from "../launch/ComposerProvider";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { launchAgainFailed } from "../api/board";
import { forgeTag } from "../forge";
import { IconButton } from "../layout/IconButton";
import { Icon, type IconName } from "../layout/icons";
import { focusStop } from "../layout/rowNav";
import { tallied, type PaneSummary } from "../layout/registry";
import { ShortName, TaskTitle } from "../layout/TaskTitle";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { useRevealPane } from "../layout/nav";
import { doneTickets } from "./activity";
import { CalmPlate, useClearFilterAction } from "./Calm";
import { isBoardVirgin, offlineStamp } from "./calm";
import { rawLabel } from "../store/plainFields";
import type { TicketAction } from "../store/store";
import { safeStorage } from "../theme/prefs";
import { activityOf } from "./activity";
import { AskLink, askWord, useAskJump } from "./AskLink";
import { AGE_TICK_MS, useDeadline, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import {
  autoOpenGroups,
  canClose,
  canPause,
  brokenPrs,
  groupCounts,
  groupKeys,
  inheritedStatus,
  issueLayout,
  joinTag,
  lastNote,
  markOf,
  noteBy,
  noteOf,
  pendingActs,
  prChip,
  rowAt,
  runningAt,
  stateWord,
  ticketPill,
  TIX_BY,
  TIX_BY_WORD,
  tixTally,
  trimWords,
  workerName,
  workersOf,
  WORDS,
  type IssueGroup,
  type IssueItem,
  type IssueLayout,
  type IssueRow,
  type PrChip,
  type RowDeco,
  type TixBy,
} from "./issues";
import { GONE_MS, pinStyle, useHeldHeights, useInUse, useLiveEdge, type HeldHeights } from "./liveEdge";
import { Checks, Fact, Journey, Story, StoryToggle } from "./Journey";
import { prChecks, silentAt, stageWord, stallsOf, ticketStage, type Stalls } from "./journey";
import { Glyph, Mark, type MarkState } from "./Mark";
import { minsSince } from "./initiatives";
import { usePaneMemory } from "./memory";
import { askedPr } from "./decisionFacts";
import { age, plain, safeUrl, shortRef } from "./needs";
import { ThreadLink } from "./NeedsYou";
import { flashMs } from "./NewIssues";
import { prNumIn, prRefIn, routeOf, type LivePr } from "./prs";
import { taskTitle } from "./glanceBrief";
import { groupSignature, ISSUE_PROGRESS, projectsOf, slotsText, statusText, type Project } from "./projects";
import { ProgressMeter } from "./ProgressMeter";
import { ProjectStatus } from "./ProjectStatus";
import { feedOf } from "./activity";
import { STAGES } from "./journey";
import { ctlItem, linkItem, openChange } from "./rowItems";
import { minsText, sinceMins, ticketState, titleOf, workerState, type RowState, type Ticket, type TreeWorker } from "./tickets";
import { useShownDispatch, type ShownDispatch } from "./useDispatch";
import "../layout/peek.css";
import "./issues.css";

const BY_KEY = "t3board.tixBy";
const BY_WORD: Record<TixBy, string> = { initiative: "Initiative", state: "State", repo: "Repo" };
const SHORT_DOCK = 260;
const NEWS_ROW = 26;
const PANE_GAP = 8;

interface Hold {
  open: boolean;
  att: boolean;
  cards: readonly string[];
}

const NO_FOLDS: ReadonlyMap<string, Hold> = new Map();
const NO_QUIET: ReadonlyMap<string, boolean> = new Map();
const NO_WORKERS: ReadonlySet<string> = new Set();

export const TICKET_SHOW_KEY = "issues:show";

function storedBy(): TixBy {
  try {
    const v = safeStorage()?.getItem(BY_KEY);
    return TIX_BY.find((b) => b === v) ?? "initiative";
  } catch {
    return "initiative";
  }
}

function storeBy(by: TixBy): void {
  try {
    safeStorage()?.setItem(BY_KEY, by);
  } catch {
    return;
  }
}

const INITIAL_BY = storedBy();

export function useTixBy(): [TixBy, (by: TixBy) => boolean] {
  const [by, setByMem] = usePaneMemory<TixBy>("issues:by", INITIAL_BY);
  const setBy = useCallback(
    (next: TixBy) => {
      if (next === by) return false;
      setByMem(next);
      storeBy(next);
      return true;
    },
    [by, setByMem],
  );
  return [by, setBy];
}

const shownEl = (el: Element | null): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

interface Spot {
  news: boolean;
  key: string | null;
  group: string | null;
}

type Act = (key: string, action: TicketAction, label: string) => void;

interface Seen {
  key: string;
  gid: string;
  label: string;
  after: string | null;
}

interface Stand extends Seen {
  text: string;
  until: number;
}

const NO_STANDS: readonly Stand[] = [];

function seenOf(L: IssueLayout): Seen[] {
  return L.groups.flatMap((g) => {
    let after: string | null = null;
    return g.items.flatMap((x) => {
      if (!x.r) return [];
      const seen = { key: x.r.key, gid: g.id, label: x.r.t.label, after };
      after = x.r.key;
      return [seen];
    });
  });
}

function goneText(view: ShownDispatch, label: string): string {
  if (view.d.tickets.some((t) => t.label === label && t.done)) return `${label} finished and moved to Done`;
  return view.d.every.some((t) => t.label === label) ? `${label} hidden by the filter` : `${label} left the board`;
}

function GoneLine({ s }: { s: Stand }) {
  return (
    <div role="listitem" className="ix-gone" data-key={s.key} data-gone="">
      {s.text}
    </div>
  );
}

interface RowCtx {
  now: number;
  stalls: Stalls;
  busy: ReadonlySet<string>;
  act: Act;
  jump: (card: PlacedCard, from: HTMLElement | null) => void;
  sopen: ReadonlySet<string>;
  flipStory: (key: string, label: string) => void;
  external: ReadonlySet<string>;
  projects: ReadonlyMap<string, Project> | null;
  feed: readonly { ticket?: string | null; head?: string | null; kind?: string | null }[];
  read: number;
  arrive: (key: string) => boolean;
  pin: HeldHeights["pin"];
}

const TICKET_PR = ".ix-tp > a.ix-pr";

export function ticketMenu(row: HTMLElement): MenuSpec | null {
  if (row.dataset.gone !== undefined || !row.dataset.key) return null;
  const label = row.querySelector(".ix-l")?.textContent ?? row.dataset.key;
  const fold = row.querySelector(".ix-open");
  return {
    label: `Actions for ${label}`,
    items: [
      ctlItem(row, "button.ix-t", "Inspect", "inspect"),
      ctlItem(row, ".ix-open", fold?.getAttribute("aria-expanded") === "true" ? "Fold the story" : "Unfold the story", "story"),
      linkItem(row, ".ix-l a", "Open thread", true, "thread"),
      linkItem(row, TICKET_PR, openChange(row, TICKET_PR), false, "pr"),
      "sep",
      ctlItem(row, ".ix-needs", "Go to card", "card"),
      "sep",
      ctlItem(row, '.ix-side [data-act="pause"], .ix-side [data-act="resume"]', undefined, "pause"),
      ctlItem(row, '.ix-side [data-act="close"]', "Close ticket", "close"),
      ctlItem(row, '.ix-side [data-act="retry"]', "Retry launch", "retry"),
      ctlItem(row, '.ix-side [data-act="drop"]', "Drop launch", "drop"),
    ],
  };
}

function useLayoutView(view: ShownDispatch | null, by: TixBy): IssueLayout | null {
  return useMemo(() => (view ? issueLayout(view.shown, by, { fx: view.fx, cards: view.shown.attention.due, tree: view.board.tree, stalls: stallsOf(view) }) : null), [view, by]);
}

function actionKey(a: TicketAction): string {
  return "label" in a ? `${a.kind}:${a.label}` : `${a.kind}:${a.thread}`;
}

const ACT_ICON: Record<TicketAction["kind"], IconName> = { pause: "pause", resume: "resume", close: "close", retry: "retry", drop: "drop", settle: "clear", restore: "retry" };

function ActBtn({ action, label, aria, ctx, scoped }: { action: TicketAction; label: string; aria: string; ctx: RowCtx; scoped?: boolean }) {
  const key = actionKey(action);
  const busy = ctx.busy.has(key);
  return (
    <IconButton
      icon={ACT_ICON[action.kind]}
      label={label}
      labelled={!!scoped}
      name={aria}
      small
      className="ix-act"
      data-act={action.kind}
      aria-disabled={busy || undefined}
      onClick={() => {
        if (!busy) ctx.act(key, action, aria);
      }}
    />
  );
}

function PauseBtn({ x, label, ctx, scope, worded }: { x: TreeWorker; label: string; ctx: RowCtx; scope?: "ticket" | "worker" | undefined; worded?: boolean }) {
  if (!x.thread || !canPause(x)) return null;
  const paused = !!x.paused;
  const verb = paused ? "Resume" : "Pause";
  const action = scope ? `${verb} ${scope}` : verb;
  return (
    <ActBtn
      action={{ kind: paused ? "resume" : "pause", thread: x.thread }}
      scoped={!!scope || !!worded}
      label={action}
      aria={`${action} ${label}`}
      ctx={ctx}
    />
  );
}

function PrLink({ chip, t, owner, withState, onInspect }: { chip: PrChip; t: Ticket; owner: string; withState: boolean; onInspect: ((from: HTMLElement) => void) | null }) {
  const name = `${prRefIn(chip.pr, t)} ${chip.said}`;
  const click = (e: MouseEvent<HTMLAnchorElement>) => {
    if (!onInspect || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    onInspect(e.currentTarget);
  };
  return (
    <a
      className="ix-pr"
      href={chip.pr.url}
      target="_blank"
      rel="noopener noreferrer"
      aria-label={`${name} for ${owner}${forgeTag(chip.pr.url)}`}
      title={withState ? undefined : name}
      onClick={click}
    >
      <Mark state={PR_TROUBLE.has(chip.word) ? "alert" : chip.mark} word={`${prNumIn(chip.pr, t)}${withState ? ` ${chip.word}` : ""}`} pill />
    </a>
  );
}

function Worker({
  w,
  t,
  cards,
  inspect,
  ctx,
}: {
  w: TreeWorker;
  t: Ticket;
  cards: readonly PlacedCard[];
  inspect: ((worker: string, from: HTMLElement) => void) | null;
  ctx: RowCtx;
}) {
  const st = workerState(w, cards);
  const tpr = prChip(t.pr);
  const chip = prChip(w.pr);
  const same = !!(chip && tpr && chip.pr.url === tpr.pr.url);
  const raw = workerName(w, t);
  const single = raw === "PR 1/1" && t.workers?.length === 1;
  const name = single ? "Worker" : raw;
  const link = safeUrl(w.link);
  const id = w.thread ?? w.label ?? null;
  const open = inspect && id ? (from: HTMLElement) => inspect(id, from) : null;
  const click = (e: MouseEvent<HTMLSpanElement>) => {
    const el = e.target as HTMLElement;
    if (!open || e.defaultPrevented || e.button !== 0 || el.closest("a, button")) return;
    e.stopPropagation();
    open(e.currentTarget);
  };
  return (
    <span className="ix-w" data-single={single ? "" : undefined} data-worker={id ?? undefined} title={`${w.label ?? ""}, ${WORDS[st]}${chip ? `, ${prRefIn(chip.pr, t)} ${chip.word}` : ""}`} onClick={click}>
      {open ? (
        <button type="button" className="ix-wi" aria-label={`Inspect worker ${w.label ?? name}, ${WORDS[st]}`} onClick={(e) => open(e.currentTarget)}>
          <Mark state={st} word={WORDS[st]} mins={minsSince(w.upAt, ctx.now)} />
          {single && !link ? <span className="ix-wi-t">Inspect worker</span> : null}
        </button>
      ) : (
        <Mark state={st} word={WORDS[st]} mins={minsSince(w.upAt, ctx.now)} />
      )}
      {link ? (
        <ThreadLink href={link} label={`Open worker thread ${w.label ?? name}, ${WORDS[st]}`}>
          {name}
        </ThreadLink>
      ) : single && open ? null : (
        <span className="ix-wn">{name}</span>
      )}
      {chip && !same ? <PrLink chip={chip} t={t} owner={w.label ?? name} withState={PR_TROUBLE.has(chip.word)} onInspect={open} /> : null}
      {w.paused && canPause(w) ? <Mark state="pause" word="paused" pill /> : null}
      <PauseBtn x={w} label={w.label ?? name} ctx={ctx} scope="worker" />
    </span>
  );
}

const PR_TROUBLE = new Set(["failing", "CI failing", "conflict", "changes"]);
const BROKEN_SHOWN = 2;
const BROKEN_CHIP: Readonly<Record<string, string>> = { "CI failing": "CI failing", "in conflict": "conflict", "to change": "changes" };

function brokenChip(pr: LivePr, broken: string): PrChip {
  const chip = prChip(pr)!;
  const word = BROKEN_CHIP[broken]!;
  return PR_TROUBLE.has(chip.word) ? chip : { ...chip, mark: "alert", word, said: word };
}

type Heads = ReadonlyMap<string, readonly [shut: number, open: number]>;
const NO_HEADS: Heads = new Map();

interface Room {
  px: number;
  narrow: boolean;
  told: boolean;
  big: boolean;
  heads: Heads;
}
const STOPPED: ReadonlySet<string> = new Set(["fail", "pause", "wait"]);

function samePill(chip: PrChip, pill: [MarkState, string] | null): boolean {
  return pill?.[0] === "pr-review" ? chip.word === "open" || chip.word === "review" : pill?.[0] === "pr-green" && chip.word === "ready";
}

function execPill(t: Ticket): [MarkState, string] | null {
  const p = ticketPill(t, [], ticketState(t, []));
  return p[0] === "idle" || p[0] === "wait" ? null : p;
}

function Row({ r, d, hidden, ctx }: { r: IssueRow; d: RowDeco | undefined; hidden: boolean; ctx: RowCtx }) {
  const { current, inspect } = useInspector();
  const { t, cards } = r;
  const st = ticketState(t, cards);
  const target: InspectTarget | null = t.thread ? { kind: "ticket", key: t.thread, worker: null } : null;
  const title = titleOf(t);
  const tag = joinTag(t);
  const chip = prChip(t.pr);
  const carded = cards.length > 0;
  const pill = d?.inherit ?? (carded ? execPill(t) : ticketPill(t, cards, st, r.snoozed));
  const route = routeOf(t);
  const pa = pendingActs(t);
  const at = rowAt(t, cards);
  const wv = workersOf(t, cards, true);
  const label = t.label;
  const project = d?.watcher ? ctx.projects?.get(d.gid) : null;
  const shared = title && project && title.replace(/^Epic:\s*/i, "").toLowerCase() === project.short.toLowerCase();
  const word = stateWord(t, st);
  const open = (from: HTMLElement, worker: string | null = null, pr?: string) => {
    if (target) inspect({ ...target, worker, ...(pr && { pr }) }, from);
  };
  const tlink = safeUrl(t.link);
  const run = d?.run ?? null;
  const own = noteOf(t);
  const heard = st === "idle" ? lastNote(t, ctx.feed) : null;
  const note = own || (heard?.text ?? "");
  const by = own ? noteBy(t) : (heard?.by ?? null);
  const cause = st === "idle" ? heard : note ? { text: note, by } : null;
  const act = activityOf(t);
  const first = cards[0];
  const workers = (
    <span className="ix-ws">
      {wv.shown.map((w) => (
        <Worker key={w.thread ?? w.label} w={w} t={t} cards={cards} inspect={target ? (worker, from) => open(from, worker) : null} ctx={ctx} />
      ))}
    </span>
  );
  const sopen = ctx.sopen.has(r.key);
  const pinned = ctx.pin(r.key, sopen);
  const sid = useId();
  const stage = ticketStage(t);
  const quietFor = sinceMins(t, ctx.now);
  const silent = silentAt(stage, st, quietFor, cards);
  const stalledSilent = ctx.stalls(r);
  const live = wv.all.filter((w) => !w.done);
  const broken = brokenPrs(t).map(({ pr, w, word }) => ({ w, c: brokenChip(pr, word) }));
  const trouble = broken.some(({ c }) => c.pr.url === t.pr?.url);
  const more = broken.length - BROKEN_SHOWN;
  const checks = prChecks(chip?.pr);
  const flip = () => ctx.flipStory(r.key, label);
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || el.closest(".story, input, textarea")) return;
    if ((e.key === "ArrowRight" && !sopen) || (e.key === "ArrowLeft" && sopen)) {
      e.preventDefault();
      flip();
    }
  };
  const tlinkEl = tlink ? (
    <ThreadLink href={tlink} label={`Open thread ${label}`}>
      {label}
    </ThreadLink>
  ) : (
    label
  );
  return (
    <div
      role="listitem"
      className="ix-row"
      data-fit-row=""
      data-key={r.key}
      data-thread={t.thread ?? undefined}
      data-state={st}
      data-init={d?.gid}
      data-watcher={d?.watcher ? "" : undefined}
      data-rel={d?.rel ?? undefined}
      data-receded={d?.receded ? "" : undefined}
      data-step={route ? "" : undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      data-arrive={ctx.arrive(r.key) ? "" : undefined}
      data-pinned={pinned ? "" : undefined}
      data-open={sopen ? "" : undefined}
      style={pinStyle(pinned)}
      aria-label={`${label}, ${d?.inherit ? `epic watcher, ${d.inherit[1].toLowerCase()}` : word}`}
      hidden={hidden}
      onClick={(e) => {
        const el = e.target as HTMLElement;
        if (e.defaultPrevented || e.button !== 0 || el.closest("a, button, .story")) return;
        flip();
      }}
      onKeyDown={keys}
    >
      <span className="ix-mk" data-lent={d?.inherit ? "" : undefined} title={word}>
        <Mark state={markOf(st, cards)} word={word} mins={minsSince(runningAt(t), ctx.now)} />
      </span>
      <div className="ix-1">
        <span className="ix-tr">
        {title ? (
          target ? (
            <button type="button" className="ix-t" aria-label={`${shared ? "Inspect epic" : "Inspect"} ${label}: ${title}`} onClick={(e) => open(e.currentTarget)}>
              {shared ? "Inspect epic" : <TaskTitle text={title} />}
            </button>
          ) : (
            <span className="ix-t">
              <TaskTitle text={title} />
            </span>
          )
        ) : target ? (
          <button type="button" className="ix-t ix-t-bare" aria-label={`Inspect ${label}`} onClick={(e) => open(e.currentTarget)}>
            {label}
          </button>
        ) : null}
        <span className="ix-l">{tlinkEl}</span>
        </span>
        <span className="ix-state">
          {live.length > 1 || live.some((w) => w.paused) ? (
            <span className="ix-crew" title={live.map((w) => `${workerName(w, t)} ${WORDS[workerState(w, cards)]}`).join(", ")}>
              <Glyph state={live.length > 1 ? workerState(live[0]!, cards) : "pause"} />
              <span className="num">{live.length > 1 ? `${live.length} workers` : "Worker paused"}</span>
            </span>
          ) : null}
          {route ? (
            <span className="ix-step num" title={`Step ${route.step} of ${route.of} · ${route.merged} merged`}>
              Step {route.step}/{route.of}
            </span>
          ) : null}
          {pill && !(pill[0] === "alert" && broken.length) ? <Mark state={pill[0]} word={pill[1]} pill /> : null}
          {r.snoozed.length && pill?.[1] !== "Snoozed" ? <Mark state="wait" word="Snoozed" pill /> : null}
          {act ? (
            <span className="ix-activity" data-activity={act.code} title={`Current activity: ${act.label}`}>
              {act.label}
            </span>
          ) : null}
          {tag && t.status === "stuck" ? (
            <span className="ix-tag" data-stuck="">
              {tag}
            </span>
          ) : null}
          {broken.slice(0, BROKEN_SHOWN).map(({ w, c }) => (
            <span key={c.pr.url} className="ix-tp">
              <PrLink chip={c} t={t} owner={w ? workerName(w, t) : label} withState onInspect={target ? (from) => open(from, w?.thread ?? w?.label ?? null, c.pr.url) : null} />
            </span>
          ))}
          {more > 0 ? (
            <button type="button" className="ix-more num" aria-label={`Inspect ${label}: ${more} more pull ${more === 1 ? "request" : "requests"} to fix`} title={broken.slice(BROKEN_SHOWN).map(({ c }) => `${prRefIn(c.pr, t)} ${c.word}`).join(", ")} onClick={(e) => open(e.currentTarget)}>
              +{more}
            </button>
          ) : null}
          {d?.holds ? (
            <span className="ix-holds num" title={`${label} holds ${d.holds[0]} issues directly and ${d.holds[1]} in all`}>
              Holds {d.holds[0]}/{d.holds[1]}
            </span>
          ) : null}
          {t.thread && ctx.external.has(t.thread) ? (
            <span title="Blocked from outside: labelled blocked: external, or every open blocker is outside the covered repos">
              <Mark state="external" word="external" pill />
            </span>
          ) : null}
        </span>
        {first ? (
          <div className="ix-asks">
            {cards.map((c, i) => (
              <AskLink
                key={c.id}
                card={c}
                target={cards.length > 1 ? `${label} (${i + 1})` : label}
                text={cards.length > 1 ? `View ${askWord(c)} ${i + 1}` : undefined}
                className="ix-needs"
                brief={cards.length === 1}
                pr={askedPr(c, t)}
                jump={ctx.jump}
              />
            ))}
          </div>
        ) : null}
      </div>
      <Journey at={stage} tone={markOf(st, cards)} />
      <span className="ix-when" title={silent && quietFor !== null ? `No progress for ${minsText(quietFor)} in ${stageWord(stage)}` : undefined}>
        <span className="ix-stage">{stageWord(stage)}</span>
        {silent ? (
          stalledSilent ? (
            <span className="ix-silent" data-stalled="">
              <Mark state="pause" word="stalled" />
            </span>
          ) : (
            <b className="ix-silent">silent</b>
          )
        ) : null}
        <span className="ix-age num" title={at.iso ?? at.local ?? undefined}>
          {silent && quietFor !== null ? minsText(quietFor) : at.iso ? age(at.iso, ctx.now) : (at.local ?? "")}
        </span>
      </span>
      <StoryToggle className="ix-open" open={sopen} id={sid} name={label} onToggle={flip} />
      {cause && (STOPPED.has(st) || (silent && st === "idle")) && !sopen ? (
        <span className={`ix-cause s-${st}`} title={cause.by ? `${cause.by}: ${cause.text}` : cause.text}>
          {trimWords(cause.text, 110)}
        </span>
      ) : null}
      <Story id={sid} open={sopen}>
        <Fact name="Pace">
          {quietFor !== null && !cards.length ? (
            <span className="num" data-silent={silent ? "" : undefined}>
              {silent ? <><b>Silent: </b>no progress for {minsText(quietFor)}</> : `Last progress ${minsText(quietFor)} ago`}
            </span>
          ) : null}
          {tag && t.status !== "stuck" ? <span className="ix-tag">{tag}</span> : null}
          {d?.chip ? (
            <span className={d.chipHide === "all" ? "sr" : "ix-chip"} data-hide={d.chipHide ?? undefined} title={d.chipHide === "all" ? undefined : (d.chipTip ?? undefined)}>
              {d.chip}
            </span>
          ) : null}
          {d?.watch ? <span className="ix-chip ix-watch">{d.watch}</span> : null}
          {!first && run ? (
            <span className="ix-note" data-run="" title={run}>
              {run}
            </span>
          ) : null}
        </Fact>
        {wv.all.length ? <Fact name="Crew">{workers}</Fact> : null}
        {chip ? (
          <Fact name="PR">
            {trouble ? null : (
              <span className="ix-tp">
                <PrLink chip={chip} t={t} owner={label} withState={!samePill(chip, pill)} onInspect={target ? (from) => open(from) : null} />
              </span>
            )}
            <Checks list={checks} />
            {chip.pr.head ? <span className="ix-mono">{chip.pr.head.slice(0, 7)}</span> : null}
          </Fact>
        ) : null}
        {note && ((!first && !run) || act) ? (
          <Fact name="Latest">
            <span className="ix-note" title={by ? `${by}: ${note}` : note}>
              {by ? <span className="ix-by">{by}:</span> : null}
              {by ? ` ${note}` : note}
            </span>
          </Fact>
        ) : null}
        <Fact name="Do">
          <span className="ix-side">
            {target ? (
              <button type="button" className="story-go ix-inspect" aria-label={`Open ${label} in the inspector`} onClick={(e) => open(e.currentTarget)}>
                Inspect
              </button>
            ) : null}
            {tlink ? (
              <ThreadLink href={tlink} label={`Open the thread of ${label}`} className="story-go">
                Open thread
              </ThreadLink>
            ) : null}
            <PauseBtn x={t} label={label} ctx={ctx} scope={wv.all.some(canPause) ? "ticket" : undefined} worded />
            {t.thread && canClose(t) ? <ActBtn action={{ kind: "close", thread: t.thread }} label="Close" aria={`Close ${label}`} ctx={ctx} scoped /> : null}
            {pa.retry && t.launchId ? (
              <ActBtn action={{ kind: "retry", label: rawLabel(t), launchId: t.launchId }} label="Retry" aria={`Retry the launch of ${label}`} ctx={ctx} scoped />
            ) : null}
            {pa.drop && t.launchId ? (
              <ActBtn action={{ kind: "drop", label: rawLabel(t), launchId: t.launchId }} label="Drop" aria={`Drop the launch of ${label}`} ctx={ctx} scoped />
            ) : null}
          </span>
        </Fact>
      </Story>
    </div>
  );
}

const LOUD: ReadonlySet<MarkState> = new Set(["fail", "alert", "pause"]);

function GroupCounts({ g, by, now, stalls }: { g: IssueGroup; by: TixBy; now: number; stalls: Stalls }) {
  const items = groupCounts(g, by, stalls);
  if (!items.length) return null;
  const runMins = minsSince(
    g.rows.reduce<string | null>((best, r) => {
      const at = runningAt(r.t);
      return Date.parse(at ?? "") > (Date.parse(best ?? "") || 0) ? at : best;
    }, null),
    now,
  );
  return (
    <span className="ix-counts num" aria-hidden="true">
      {items.map((c, i) => (
        <span key={`${c.state}-${c.label}`} className={`ix-cnt s-${c.state}`} data-count={c.state} data-threads={c.threads.join(" ") || undefined}>
          {i > 0 ? <span className="ix-cnt-sep">·</span> : null}
          {c.state === "idle" ? (
            <span className="ix-cnt-idle">{c.label}</span>
          ) : (
            <Mark state={c.state} word={c.label} mins={c.state === "run" ? runMins : null} />
          )}
        </span>
      ))}
    </span>
  );
}

function ProgressOffer({ groups }: { groups: string }) {
  const [, publish] = usePaneMemory(ISSUE_PROGRESS, "");
  const probe = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = probe.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const check = () => publish(el.offsetWidth > 0 && el.closest('[data-preset="stacked-dispatch"]') ? groups : "");
    const watch = new ResizeObserver(check);
    watch.observe(el);
    check();
    return () => {
      watch.disconnect();
      publish("");
    };
  }, [groups, publish]);
  return <span ref={probe} className="ix-offer" aria-hidden="true" />;
}

function Tally({ text }: { text: string }) {
  const parts = text.split(" · ");
  const lone = parts[0] === "1 ticket" && parts.length === 2 && /^1 \D/.test(parts[1]!);
  if (lone)
    return (
      <>
        <span className="sr">{`${parts[0]} · 1 `}</span>
        {parts[1]!.slice(2)}
      </>
    );
  return parts.map((part, i) => (
    <span key={part} className={/\/\d+ done$/.test(part) ? "sr" : undefined}>
      {(i ? " · " : "") + part}
    </span>
  ));
}

function Group({
  g,
  by,
  measured,
  open,
  quietOpen,
  deco,
  stands,
  ctx,
  onToggle,
  onQuiet,
}: {
  g: IssueGroup;
  by: TixBy;
  measured: boolean;
  open: boolean;
  quietOpen: boolean;
  deco: ReadonlyMap<string, RowDeco>;
  stands: readonly Stand[];
  ctx: RowCtx;
  onToggle: () => void;
  onQuiet: () => void;
}) {
  const id = useId();
  const { stalls } = ctx;
  const tally = tixTally(g, by, false, stalls);
  const shown = tixTally(g, by, open, stalls);
  const project = by === "initiative" ? ctx.projects?.get(g.id) : undefined;
  const progress = measured ? project : undefined;
  const slots = progress ? slotsText(progress) : "";
  const keys = open ? "" : groupKeys(g, project && project.silent !== null ? ctx.read : null);
  const first = !open && g.items.find(({ r }) => r && !r.watcher && titleOf(r.t))?.r;
  const peek = first ? taskTitle(titleOf(first.t) || "") : "";
  const q = g.quiet;
  const one = q.length === 1 ? q[0] : undefined;
  const oneTitle = one ? titleOf(one.t) : "";
  const qlabels = q.map((r) => r.t.label).join(", ");
  const placed = new Set<string>();
  const standIns = (after: string | null): ReactNode[] =>
    stands
      .filter((x) => x.after === after && !placed.has(x.key))
      .flatMap((x) => {
        placed.add(x.key);
        return [<GoneLine key={`gone:${x.key}`} s={x} />, ...standIns(x.key)];
      });
  const lead = standIns(null);
  return (
    <div role="listitem" className="ix-group" data-group={g.id} data-kind={g.kind} data-attention={g.attention ? "" : undefined}>
      <button
        type="button"
        className="ix-hd peeks"
        data-fit-row="head"
        aria-expanded={open}
        aria-controls={id}
        aria-label={`${g.name}, ${tally}${open ? "" : `, collapsed ${keys}`}`}
        aria-description={project && [statusText(project), project.why, slots].filter(Boolean).join(". ")}
        onClick={onToggle}
      >
        <span className="ix-chev" aria-hidden="true">
          <Icon name="chevron" small />
        </span>
        {project ? (
          <span className="ix-hd-s" title={project.why || undefined}>
            <ProjectStatus x={project} />
          </span>
        ) : null}
        <span className="ix-hd-l">
          <span className="ix-hd-t">
            <ShortName full={g.name} short={project?.short ?? g.name} />
          </span>
          {project && LOUD.has(project.mark) ? <span className="ix-hd-w" aria-hidden="true">{statusText(project)}</span> : null}
          {g.sub ? <span className="ix-hd-sub">{g.sub}</span> : null}
          {keys ? <span className="ix-hd-keys">{keys}</span> : null}
        </span>
        {progress ? <span className="ix-progress" aria-hidden="true"><ProgressMeter x={progress} /></span> : null}
        {open ? null : <GroupCounts g={g} by={by} now={ctx.now} stalls={stalls} />}
        <span className="ix-hd-m peek">
          <span className="ix-hd-r num">
            <Tally text={shown} />
          </span>
          {slots ? <span className="ix-hd-slots num" aria-hidden="true">{slots}</span> : null}
          {peek && peek !== (project?.short || g.name) ? (
            <span className="ix-hd-peek" title={peek} aria-hidden="true">
              {peek}
            </span>
          ) : null}
        </span>
      </button>
      <div role="list" id={id} aria-label={`${g.name} tickets`} hidden={!open}>
        {lead}
        {g.items.map((x) => {
          if (x.sub) {
            return (
              <div key={`s:${x.sub.key}`} className="ix-sub" aria-hidden="true">
                └─ Sub-epic <b>{shortRef(x.sub.ref)}</b>
                {(x.sub.title ? ` ${x.sub.title}` : "") + (x.sub.parent ? ` (of ${shortRef(x.sub.parent)})` : "")}
              </div>
            );
          }
          const r = x.r;
          const fold =
            r === q[0] ? (
              <div role="listitem" className="ix-quiet">
                <button
                  type="button"
                  aria-expanded={quietOpen}
                  aria-label={`${quietOpen ? "Fold" : "Show"} ${q.length} idle ${q.length === 1 ? "ticket" : "tickets"}: ${qlabels}`}
                  onClick={onQuiet}
                >
                  <span className="ix-chev" aria-hidden="true">
                    <Icon name="chevron" small />
                  </span>
                  <span className="ix-qt">
                    {q.length} idle · <span className="ix-mono">{qlabels}</span>
                    {oneTitle ? `: ${oneTitle}` : ""}
                  </span>
                  <span className="ix-qact">{quietOpen ? "Fold" : "Show"}</span>
                </button>
              </div>
            ) : null;
          return (
            <Fragment key={r.key}>
              {fold}
              <Row r={r} d={deco.get(r.key)} hidden={r.quiet && !quietOpen} ctx={ctx} />
              {standIns(r.key)}
            </Fragment>
          );
        })}
        {stands.filter((x) => !placed.has(x.key)).map((x) => (
          <GoneLine key={`gone:${x.key}`} s={x} />
        ))}
      </div>
    </div>
  );
}

function EmptyTickets({ virgin, phone, doneCount, triageCount }: { virgin: boolean; phone: boolean; doneCount: number; triageCount: number }) {
  const composer = useOptionalComposer();
  const reveal = useRevealPane();
  if (!virgin && (triageCount > 0 || doneCount > 0)) {
    const action = triageCount > 0
      ? { label: triageCount === 1 ? "Triage 1 report" : `Triage ${triageCount} reports`, onClick: () => reveal("newIssues") }
      : { label: doneCount === 1 ? "Settle 1 finished" : `Settle ${doneCount} finished`, onClick: () => reveal("finished") };
    const detail = [
      doneCount > 0 ? `${doneCount} finished waiting to settle` : "",
      triageCount > 0 ? `${triageCount} waiting in Triage` : "",
    ].filter(Boolean).join(" · ");
    return (
      <CalmPlate
        kind="clear"
        size="compact"
        className="ix-empty"
        title="No open tickets."
        detail={detail}
        action={action}
        fitRow
      />
    );
  }
  if (virgin && !phone) {
    return (
      <div className="ix-virgin" data-fit-row="">
        <span className="ix-virgin-track" aria-label="Ticket stages: Launch, Build, Review, Merge">
          {STAGES.map((s, i) => (
            <Fragment key={s}>
              {i > 0 ? <span className="ix-virgin-line" aria-hidden="true" /> : null}
              <span className="ix-virgin-stop">
                <i aria-hidden="true" />
                <span>{s}</span>
              </span>
            </Fragment>
          ))}
        </span>
      </div>
    );
  }
  const showAction = !!composer && (phone || !virgin);
  return (
    <CalmPlate
      kind="empty"
      size={phone ? "compact" : "inline"}
      icon="issues"
      className="ix-empty"
      title={composer ? "No open tickets." : "No open tickets. Launch an issue to start one."}
      detail={
        composer
          ? phone
            ? "Launch an issue to put a worker on it."
            : virgin
              ? "Open tickets appear here once launched."
              : undefined
          : undefined
      }
      action={showAction ? { label: "Launch an issue", primary: phone, onClick: (el) => composer.show("launch", el) } : null}
      fitRow
    />
  );
}

export function IssuesInProgress() {
  const now = useNow(AGE_TICK_MS);
  const view = useShownDispatch(now);
  const store = useBoardStore();
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const flowData = useBoard((s) => s.flow.data);
  const clearFilter = useClearFilterAction();
  const [by, pickBy] = useTixBy();
  const [folds, setFolds] = usePaneMemory("issues:folds", NO_FOLDS);
  const [quiet, setQuiet] = usePaneMemory("issues:quiet", NO_QUIET);
  const [sopen, setSopen] = usePaneMemory("issues:story", NO_WORKERS);
  const [said, setSaid] = useState("");
  const [err, setErr] = usePaneMemory<string | null>("issues:error", null);
  const [busy, setBusy] = usePaneMemory("issues:busy", NO_WORKERS);
  const [short, setShort] = useState(false);
  const [room, setRoom] = useState<Room>({ px: 0, narrow: false, told: false, big: false, heads: NO_HEADS });
  const pane = useRef<HTMLDivElement>(null);
  const spot = useRef<Spot | null>(null);
  const toward = useRef<Element | null>(null);
  const fresh = useLayoutView(view, by);
  const edge = useLiveEdge<HTMLDivElement>();
  const { slot, extra, below, newsRef } = useSlotRoom(pane, !edge.live);
  const prior = useRef<Seen[] | null>(null);
  const wasOpen = useRef(new Map<string, boolean>());
  const inUse = useInUse(() => pane.current?.closest<HTMLElement>(".pane") ?? pane.current);
  const wasBig = useRef(false);
  const measuredAt = useRef(0);
  const foldOffer = useRef<{ folds: typeof folds; quiet: typeof quiet; shape: string; allOpen: boolean } | null>(null);
  const shownL = useRef<IssueLayout | null>(null);
  const gone = useRef(new Map<string, Stand>());
  const known = useRef<Set<string> | null>(null);
  const arriving = useRef(new Map<string, number>());
  const land = useRef<string | null>(null);
  const shape = useRef("");
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const shapeNow = `${by}|${view?.filter.sig ?? ""}`;
  if (shape.current !== shapeNow) {
    shape.current = shapeNow;
    prior.current = null;
    known.current = null;
    wasOpen.current.clear();
  }
  const freshSeen = fresh ? seenOf(fresh) : [];
  const freshKeys = new Set(freshSeen.map((x) => x.key));
  const focusLeft = !!spot.current?.key && !freshKeys.has(spot.current.key);
  const at = Date.now();
  let L = fresh;
  let held: string[] = [];
  let still = false;
  const stands = new Map<string, Stand[]>();
  if (fresh && view && prior.current && shownL.current && !edge.live && !focusLeft) {
    const frame = shownL.current;
    const byKey = new Map(fresh.groups.flatMap((g) => g.items.flatMap((x) => (x.r ? [[x.r.key, x.r] as const] : []))));
    const kept = new Map<string, IssueRow>();
    for (const g of frame.groups) {
      for (const x of g.items) {
        const r = x.r && byKey.get(x.r.key);
        if (x.r && r) kept.set(r.key, { ...r, rel: x.r.rel, chip: x.r.chip, chipHide: x.r.chipHide, quiet: x.r.quiet });
      }
    }
    held = freshSeen.filter((x) => !kept.has(x.key)).map((x) => x.key);
    const fg = new Map(fresh.groups.map((g) => [g.id, g]));
    const groups = frame.groups.flatMap((pg) => {
      const items = pg.items.flatMap((x): IssueItem[] => (x.sub ? [x] : kept.has(x.r.key) ? [{ r: kept.get(x.r.key)! }] : []));
      const rows = pg.rows.flatMap((r) => kept.get(r.key) ?? []);
      if (!rows.length) return [];
      const quiet = pg.quiet.flatMap((r) => kept.get(r.key) ?? []);
      return [{ ...(fg.get(pg.id) ?? pg), items, rows, quiet }];
    });
    const deco = new Map(fresh.deco);
    for (const g of groups) {
      const lead = g.items.find((x) => x.r?.watcher)?.r;
      for (const r of g.rows) {
        const d = frame.deco.get(r.key);
        const now = fresh.deco.get(r.key);
        if (!d || !now) continue;
        const inherit = r === lead && !r.cards.length && fresh.by === "initiative" ? inheritedStatus(fg.get(g.id)?.rows ?? g.rows) : null;
        deco.set(r.key, { ...d, watch: now.watch, run: now.run, holds: now.holds, inherit });
      }
    }
    for (const p of prior.current) {
      if (freshKeys.has(p.key)) {
        gone.current.delete(p.key);
        continue;
      }
      let g = gone.current.get(p.key);
      if (!g) {
        g = { ...p, text: goneText(view, p.label), until: at + GONE_MS };
        gone.current.set(p.key, g);
      }
      if (g.until > at) stands.set(g.gid, [...(stands.get(g.gid) ?? []), g]);
    }
    L = { ...fresh, groups, deco };
    still = true;
  } else gone.current.clear();
  if (!still) shownL.current = L;
  const pins = useHeldHeights(still, edge.el, ".ix-row", ".ix-t");
  if (L) {
    const shown = seenOf(L);
    prior.current = [...shown, ...[...stands.values()].flat()];
    const was = known.current;
    for (const x of shown) if (was && !was.has(x.key)) arriving.current.set(x.key, at + flashMs());
    known.current = new Set([...(was ?? []), ...shown.map((x) => x.key)]);
  }
  const ghosts = L ? [...stands].filter(([gid]) => !L?.groups.some((g) => g.id === gid)) : [];
  const wake = Math.min(...[...stands.values()].flat().map((x) => x.until), ...arriving.current.values());
  useDeadline(wake, (now) => {
    for (const [k, until] of arriving.current) if (until <= now) arriving.current.delete(k);
    bump();
  });
  const showHeld = () => {
    land.current = held[0] ?? null;
    prior.current = null;
    edge.toTop();
    setSaid(`Showing ${held.length} new in Issues in progress.`);
    bump();
  };
  useLayoutEffect(() => {
    const k = land.current;
    if (!k) return;
    land.current = null;
    const el = [...(edge.el()?.querySelectorAll<HTMLElement>(".ix-row") ?? [])].find((r) => r.dataset.key === k);
    const to = !el ? null : el.closest("[hidden]") ? el.closest<HTMLElement>("[data-group]")?.querySelector<HTMLElement>(".ix-hd") : el;
    if (to) focusStop(to);
  });
  const tabbed = useContext(PhoneTabsContext);
  const runs = useRef<{ g: IssueGroup; r: IssueRow; on: boolean }[]>([]);
  const [runningOpen, setRunningOpen] = useState(false);
  const runList = useId();
  const loaded = L !== null;
  const [menuOn, menu] = useRowMenu(".ix-row", ticketMenu);
  const [show, setShow] = usePaneMemory<string | null>(TICKET_SHOW_KEY, null);
  useEffect(() => {
    if (!show || !L) return;
    setShow(null);
    for (const g of L.groups) {
      const r = g.items.find((x) => x.r?.t.thread === show)?.r;
      if (!r) continue;
      setFolds(new Map(folds).set(`${by}:${g.id}`, { open: true, att: g.attention, cards: g.cards }));
      if (r.quiet) setQuiet(new Map(quiet).set(g.id, true));
      return;
    }
  }, [show, L, by, folds, quiet, setShow, setFolds, setQuiet]);

  const projects = view && projectsOf(view);
  const external = useMemo(() => {
    const out = new Set<string>();
    for (const n of view?.fx.nodes.values() ?? []) if (n.external && n.ticket?.thread) out.add(n.ticket.thread);
    return out;
  }, [view?.fx]);

  const act = useCallback<Act>(
    (key, action, aria) => {
      setBusy((b) => new Set(b).add(key));
      setErr(null);
      store
        .ticketAction(action)
        .then((r) => {
          if (action.kind !== "retry" && action.kind !== "drop") return;
          const failed = launchAgainFailed(plain(action.label), r);
          if (failed) throw new Error(failed);
          setSaid(action.kind === "retry" ? `Launching ${plain(action.label)} again.` : `Dropped ${plain(action.label)}'s launch. Its slot is free.`);
        })
        .catch((e: unknown) => {
          const msg = e instanceof Error ? e.message : String(e);
          setErr(msg || `${aria} failed.`);
        })
        .finally(() =>
          setBusy((b) => {
            const next = new Set(b);
            next.delete(key);
            return next;
          }),
        );
    },
    [store, setBusy, setErr],
  );

  const jump = useAskJump(setSaid);

  const flipStory = useCallback(
    (key: string, label: string) => {
      const next = new Set(sopen);
      const was = next.delete(key);
      if (!was) next.add(key);
      setSopen(next);
      setSaid(`${label} ${was ? "folded" : "unfolded"}.`);
    },
    [sopen, setSopen],
  );

  useLayoutEffect(() => {
    const body = pane.current?.parentElement;
    if (!body) return;
    const measure = () => {
      if (!body.isConnected) return;
      const shut = body.clientHeight < SHORT_DOCK;
      setShort(shut);
      const cs = getComputedStyle(body);
      const pad = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
      const beside = [...(pane.current?.children ?? [])].flatMap((el) => (el instanceof HTMLElement && el.offsetHeight && !el.matches(".ix-list, .sr") ? [el] : []));
      const saved = below && !shut && !beside.some((el) => el.matches(".ix-new")) ? NEWS_ROW + PANE_GAP : 0;
      const stories = [...(pane.current?.querySelectorAll<HTMLElement>(".ix-row[data-open] .story-facts") ?? [])].reduce((h, el) => h + el.offsetHeight, 0);
      const used = pad + stories + saved + beside.reduce((h, el) => h + el.offsetHeight + PANE_GAP, 0);
      const px = Math.max(0, body.clientHeight - used);
      const narrow = body.clientWidth <= 560;
      const told = !!body.closest(".bench-dock")?.querySelector('.pane[data-pane="initiatives"]:not([data-folded]) .ini-inv');
      const big = !!body.closest(".pane[data-maximized]");
      const wide = body.clientWidth;
      const seen = [...(pane.current?.querySelectorAll<HTMLElement>("[data-group] > .ix-hd") ?? [])].map((h) => [h.parentElement!.dataset.group!, h.getAttribute("aria-expanded") === "true" ? 1 : 0, h.offsetHeight] as const);
      setRoom((was) => {
        const heads = new Map(measuredAt.current === wide ? was.heads : NO_HEADS);
        measuredAt.current = wide;
        for (const [id, at, h] of seen) {
          const pair: [number, number] = [...(heads.get(id) ?? [0, 0])];
          pair[at] = h;
          heads.set(id, pair);
        }
        const same = was.px === px && was.narrow === narrow && was.told === told && was.big === big;
        return same && String([...was.heads]) === String([...heads]) ? was : { px, narrow, told, big, heads };
      });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(body);
    const mo = new MutationObserver(measure);
    if (pane.current) mo.observe(pane.current, { childList: true, subtree: true });
    return () => {
      ro.disconnect();
      mo.disconnect();
    };
  }, [loaded, sopen, below]);

  useLayoutEffect(() => {
    const was = spot.current;
    const root = pane.current;
    const a = document.activeElement;
    if (!was || !root || (a && a !== document.body && !(root.contains(a) && !shownEl(a)))) return;
    if (shownEl(toward.current)) return;
    const row = was.key ? [...root.querySelectorAll<HTMLElement>(".ix-row")].find((r) => r.dataset.key === was.key && shownEl(r)) : undefined;
    const group = was.group ? [...root.querySelectorAll<HTMLElement>("[data-group]")].find((g) => g.dataset.group === was.group) : undefined;
    const pick = (sel: string) => {
      const el = (root.closest(".pane") ?? root).querySelector(sel);
      return shownEl(el) ? el : null;
    };
    const next =
      (was.news ? pick(".ix-new") : null) ??
      row?.querySelector<HTMLElement>(".ix-t, a") ?? group?.querySelector<HTMLElement>(".ix-hd") ?? pick(".ix-hd") ?? pick(".ix-seg-btn[aria-pressed='true']");
    if (next && next !== a) next.focus();
  });

  if (!L) return <p className="pane-note">Loading the board.</p>;

  const feed = view ? feedOf(view.board) : [];
  const explained = (r: IssueRow) =>
    !room.told && r.st === "idle" && silentAt(ticketStage(r.t), r.st, sinceMins(r.t, now), r.cards) && !!lastNote(r.t, feed);
  const chosenOf = (g: IssueGroup): boolean | undefined => {
    const o = folds.get(`${by}:${g.id}`);
    return o && o.att === g.attention && o.cards.every((k) => L.live.has(k)) ? o.open : undefined;
  };
  const chosen = new Map(
    L.groups.flatMap((g) => {
      const open = chosenOf(g) ?? (quiet.get(g.id) === true || g.rows.some((r) => sopen.has(r.key)) || undefined);
      return open === undefined ? [] : [[g.id, open] as const];
    }),
  );
  const headOf = (id: string, open: boolean) => {
    const [shut, wide] = room.heads.get(id) ?? [0, 0];
    return (open ? wide || shut : shut || wide) || 32;
  };
  const autoOpen = by === "initiative" ? autoOpenGroups(L.groups, room.px, { projects, narrow: room.narrow, headOf, quietOpen: (id) => quiet.get(id) === true, explained, chosen }) : null;
  if (wasBig.current !== room.big) {
    wasBig.current = room.big;
    wasOpen.current.clear();
  }
  const heldOpen = still || !edge.live || inUse;
  const isOpen = (g: IssueGroup) => {
    const o = chosenOf(g);
    if (o !== undefined) return o;
    return (heldOpen ? wasOpen.current.get(g.id) : undefined) ?? (by !== "initiative" || g.attention || !!autoOpen?.has(g.id));
  };
  wasOpen.current = new Map(L.groups.map((g) => [g.id, isOpen(g)]));
  const quietOpen = (g: IssueGroup) => quiet.get(g.id) === true;
  const allOpenNow = L.groups.every((g) => isOpen(g) && (!g.quiet.length || quietOpen(g)));
  const offered = foldOffer.current;
  if (!inUse || offered?.folds !== folds || offered.quiet !== quiet || offered.shape !== shapeNow) foldOffer.current = { folds, quiet, shape: shapeNow, allOpen: allOpenNow };
  const allOpen = foldOffer.current?.allOpen ?? allOpenNow;
  const hold = (g: IssueGroup, open: boolean): Hold => ({ open, att: g.attention, cards: g.cards });

  const toggle = (g: IssueGroup) => {
    const was = isOpen(g);
    setFolds(new Map(folds).set(`${by}:${g.id}`, hold(g, !was)));
    setSaid(`${g.name} ${was ? "collapsed" : "expanded"}.`);
  };
  const toggleQuiet = (g: IssueGroup) => {
    const was = quietOpen(g);
    setQuiet(new Map(quiet).set(g.id, !was));
    setSaid(was ? "Idle tickets folded." : "Idle tickets shown.");
  };
  const foldAll = () => {
    const pre = `${by}:`;
    const next = new Map([...folds].filter(([k]) => !k.startsWith(pre)));
    const q = new Map<string, boolean>();
    for (const g of L.groups) {
      if (!allOpen) {
        next.set(pre + g.id, hold(g, true));
        if (g.quiet.length) q.set(g.id, true);
      } else {
        next.set(pre + g.id, hold(g, g.attention));
      }
    }
    wasOpen.current.clear();
    setFolds(next);
    setQuiet(q);
    setSaid(allOpen ? "Healthy groups folded in Issues in progress." : "Every group expanded in Issues in progress.");
  };
  const setBy = (b: TixBy) => {
    if (!pickBy(b)) return;
    setSaid(`Issues in progress grouped by ${TIX_BY_WORD[b]}.`);
  };

  const track = (e: FocusEvent<HTMLDivElement>) => {
    toward.current = null;
    const t = e.target as HTMLElement;
    spot.current = {
      news: t.matches(".ix-new"),
      key: t.closest<HTMLElement>(".ix-row")?.dataset.key ?? null,
      group: t.closest<HTMLElement>("[data-group]")?.dataset.group ?? null,
    };
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget as Node | null;
    toward.current = to && e.currentTarget.contains(to) ? (to as Element) : null;
    if (to ? !e.currentTarget.contains(to) : shownEl(e.target)) spot.current = null;
  };

  const ctx: RowCtx = { now, stalls: view ? stallsOf(view) : () => false, busy, act, jump, sopen, flipStory, external, projects, feed, read: view?.read ?? now, arrive: (k) => (arriving.current.get(k) ?? 0) > at, pin: pins.pin };
  const unmatched = !!view?.filter.on;
  const frame = shownL.current?.groups ?? L.groups;
  const comparable = by === "initiative" && frame.length >= 3 && frame.every((g) => !g.attention);
  const compareProgress = !tabbed && !unmatched && frame.length >= 4 && frame.some(g => g.rows.length > 1 || g.init?.progress.total != null);
  const measured = comparable && compareProgress && L.groups.every(g => projects?.has(g.id));
  const goTo = (g: IssueGroup, r: IssueRow) => {
    setRunningOpen(false);
    land.current = r.key;
    setFolds(new Map(folds).set(`${by}:${g.id}`, hold(g, true)));
    if (r.quiet) setQuiet(new Map(quiet).set(g.id, true));
    bump();
  };
  const lines = tabbed && by !== "state" ? L.groups.flatMap((g) => g.rows.map((r) => ({ g, r, on: r.st === "run" && !r.watcher && !ctx.stalls(r) }))) : [];
  if (!still) runs.current = lines.filter((x) => x.on);
  const running = runs.current.map((was) => lines.find((x) => x.r.key === was.r.key) ?? { ...was, on: false });
  const movingNow = running.filter((x) => x.on).length;

  const news = held.length ? (
    <button ref={newsRef} type="button" className="ix-new" aria-label={`Show ${held.length} new in Issues in progress`} onClick={showHeld}>
      {held.length} new
    </button>
  ) : null;
  const ctl = (
    <div className="ix-ctl">
      {extra ? news : null}
      <div className="ix-seg" data-idle={!frame.length && !unmatched && !held.length && !ghosts.length ? "" : undefined} role="group" aria-label="Group issues by">
        {TIX_BY.map((b) => (
          <button key={b} type="button" className="ix-seg-btn" aria-pressed={by === b} onClick={() => setBy(b)}>
            {BY_WORD[b]}
          </button>
        ))}
      </div>
      <button
        type="button"
        className="ix-fold"
        aria-label={allOpen ? "Fold healthy groups in Issues in progress" : "Expand every group in Issues in progress"}
        aria-hidden={L.groups.length ? undefined : true}
        disabled={!L.groups.length}
        data-off={L.groups.length ? undefined : ""}
        onClick={foldAll}
      >
        <span data-off={allOpen ? undefined : ""}>Fold healthy</span>
        <span data-off={allOpen ? "" : undefined}>Expand all</span>
      </button>
    </div>
  );
  return (
    <div
      ref={pane}
      className="ix-pane" data-motion-held={!edge.live ? "" : undefined}
      data-fit=""
      data-by={by}
      data-short={short ? "" : undefined}
      data-news-below={below ? "" : undefined}
      onFocus={track}
      onBlur={untrack}
    >
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {slot ? createPortal(ctl, slot) : ctl}
      {err ? (
        <p className="ix-err" role="alert">
          <span className="ix-err-text">{err}</span>
          <button type="button" className="ix-act" onClick={() => setErr(null)}>
            Close
          </button>
        </p>
      ) : null}
      {running.length ? (
        <div className="ix-runs" role="group" aria-label="Moving now">
          <button type="button" className="ix-running" aria-expanded={runningOpen} aria-controls={runList} onClick={() => setRunningOpen(!runningOpen)}>
            <Mark state="run" word={`${movingNow} ${movingNow === 1 ? "issue" : "issues"} moving`} />
            <Icon name="chevron" small />
          </button>
          <div id={runList} hidden={!runningOpen}>
            {running.map(({ g, r, on }) => (
              <button key={r.key} type="button" onClick={() => goTo(g, r)}>
                <b>{taskTitle(titleOf(r.t) || r.t.label || "")}</b>
                <span className="num">{on ? r.t.label : `${r.t.label} · not moving now`}</span>
              </button>
            ))}
          </div>
        </div>
      ) : null}
      {L.groups.length || ghosts.length ? (
        <div
          ref={edge.ref}
          className="ix-list"
          data-keep-scroll="list"
          role="list"
          aria-label="Issues in progress"
          {...menuOn}
          {...edge.props}
          onClickCapture={(e) => {
            pins.free(e);
            menuOn.onClickCapture(e);
          }}
          onFocusCapture={pins.reveal}
        >
          {measured ? <ProgressOffer groups={groupSignature(L.groups)} /> : null}
          {L.groups.map((g) => (
            <Group
              key={g.id}
              g={g}
              by={by}
              measured={measured}
              open={isOpen(g)}
              quietOpen={quietOpen(g)}
              deco={L.deco}
              stands={stands.get(g.id) ?? NO_STANDS}
              ctx={ctx}
              onToggle={() => toggle(g)}
              onQuiet={() => toggleQuiet(g)}
            />
          ))}
          {ghosts.map(([gid, list]) => (
            <div key={`ghost:${gid}`} role="listitem" className="ix-group" data-group={gid} data-ghost="">
              <div role="list" aria-label="Tickets that left">
                {list.map((x) => (
                  <GoneLine key={`gone:${x.key}`} s={x} />
                ))}
              </div>
            </div>
          ))}
        </div>
      ) : offline && !(unmatched && view?.d.open.length) ? (
        <CalmPlate
          kind="offline"
          size="inline"
          className="ix-empty"
          title="Offline. Open tickets unconfirmed."
          meta={offlineStamp(lastLiveAt)}
          fitRow
        />
      ) : unmatched ? (
        <CalmPlate
          kind="filtered"
          size="compact"
          className="ix-empty"
          title="No open tickets match the filter."
          meta={view?.d.open.length ? `${view.d.open.length} hidden` : undefined}
          action={clearFilter}
          fitRow
        />
      ) : (
        <EmptyTickets
          virgin={isBoardVirgin(view?.board ?? null, flowData)}
          phone={tabbed}
          doneCount={doneTickets(view?.board ?? null).length}
          triageCount={view?.board.counts.newIssues ?? 0}
        />
      )}
      {extra ? null : news}
      {menu}
      <Glide
        root={pane}
        rows=".ix-hd, .ix-row"
        cue=".ix-hd-s .mark, .ix-mk .mark"
        push={folds}
        signature={L.groups.map((g) => `${g.id}:${isOpen(g)}:${projects?.get(g.id)?.state ?? ""}:${g.rows.map((r) => `${r.key}=${r.st}`).join()}`).join("\n")}
        paused={still}
      />
    </div>
  );
}

export function useIssuesSummary(): PaneSummary {
  const now = useNow(AGE_TICK_MS);
  const view = useShownDispatch(now);
  return useMemo(() => {
    if (!view) return { count: null, text: "Loading", urgency: null };
    const rows = view.shown.groups.flatMap((g) => g.rows);
    const n = rows.length;
    const total = view.d.open.length;
    const count = view.filter.count(n, total);
    if (!n) return { count, text: total ? "None match" : "None open", urgency: null };
    const on = (st: RowState) => rows.filter((r) => r.st === st).length;
    const [needing, blocked, failed] = [on("need"), on("blocked"), on("fail")];
    const both = blocked > 0 && failed > 0;
    return tallied(count, [
      { tone: "blocker", n: blocked + failed, word: both ? "to fix" : blocked ? "blocked" : "failed", parts: both ? `${blocked} blocked, ${failed} failed` : undefined },
      { tone: "gate", n: needing, word: needing === 1 ? "needs you" : "need you" },
      { tone: "stalled", n: rows.filter(stallsOf(view)).length, word: "stalled" },
    ]);
  }, [view, now]);
}
