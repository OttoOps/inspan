import { useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FormEvent, type FocusEvent, type KeyboardEvent, type MouseEvent, type MutableRefObject, type PointerEvent, type ReactNode, type Ref } from "react";
import { createPortal, flushSync } from "react-dom";
import { setPaneNews } from "./paneNews";
import { cardInstance, cardKey, cardThread, decisionOf as decisionSeq } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { CardAsk } from "../api/generated/CardAsk";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { RunCard } from "../api/generated/RunCard";
import type { RunTarget } from "../api/generated/RunTarget";
import { UndoCountdown } from "../layout/UndoCountdown";
import { usePaneMemory } from "./memory";
import { DEFAULT_UNDO_SECS } from "../api/undo";
import { dockSpan, offDock, watchClips } from "../layout/dock";
import { Icon, type IconName } from "../layout/icons";
import { IconButton, IconTip } from "../layout/IconButton";
import { useBoardFilter } from "../filter/FilterProvider";
import { useOpenRun } from "../graph/RunDialog";
import { tallied, type PaneSummary } from "../layout/registry";
import { placeMenu, useMenuDismiss, useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { rawLabel } from "../store/plainFields";
import type { CardSend, DraftMode, KeptDraft } from "../store/store";
import { isStale } from "../store/store";
import { age, answerable, answerText, bottleneckOf, cardName, cardOptions, choiceMeanings, reviewChoices, decisionNote, decisionOf, decisionSource, dismissable, optNo, optText, escalationFacts, escalationHead, evidenceRefs, glanceRequest, looseTileSummary, opensThread, FlowIndex, isFail, isMergeGate, keepCausesTogether, parseAsk, plain, refKey, replyable, safeUrl, shortRef, sortCards, ticketOf, ticketTitle, tileAsk, tileKey, tileKind, tilePr, pillTakes, sameCause, toneOf, type SameCause, type TilePr, type Ask } from "./needs";
import { AGE_TICK_MS, useDeadline, useNow } from "./hooks";
import { baselineAsks, flushAskFolds, foldKey, useAskFold } from "./askFold";
import { plainWithUrls, splitLabel } from "./markdown";
import { useOpenFull } from "./FullMessage";
import { exceptionAction, ReviewException } from "./ExceptionDecision";
import { BottleneckBadge } from "./BottleneckBadge";
import { prIdentity, prVerdict } from "./prs";
import { ticketsOf } from "./tickets";
import { textClipped, useAnswerDetail, useAnswerWhy, type AnswerHandlers } from "./AnswerDetail";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { requestIntent, taskTitle } from "./glanceBrief";
import { useSense, type AskKind } from "./sense";
import { TaskTitle } from "../layout/TaskTitle";
import { BehindLine, Checks, FateGlyph, sentWord, TAKEOFF, Trail, useDecisionFacts, VerdictMark, type Flights, type Sent } from "./Decision";
import { behindOf, fateOf, treePr, type Behind } from "./decisionFacts";
import "./needs.css";
import { CardLink, DISCUSS_EVENT, OPT_EVENT, REPLY_EVENT, RefTab, RefText, RefTime, TicketGo } from "./RefChip";
import { refIndex, tokPrs } from "./refs";
import { ctlItem } from "./rowItems";
import { GUARD_MS, HOLD_FREE, MOVE_MS, hovered, usePaneHold } from "./liveEdge";
import { flashMs } from "./NewIssues";
import { focusStop, startsInView } from "../layout/rowNav";
import { ROOM_EVENT, layoutTop } from "../layout/stackedDispatch";
import { usePaneSlot } from "../layout/paneSlot";
import { timing } from "../layout/spring";
import { singleKey } from "../shell/keys";
import { GlanceContext, GlanceOverviewSlot, PhoneTabsContext, useGlance, WorkbenchContext } from "../layout/context";
import { useRevealPane } from "../layout/nav";
import { useNeedsTally } from "../filter/useNeedsYouCount";
import { targetOf, useAttention, type Tally } from "./attention";
import { calmSummary, heldSummary, type CalmSummary } from "./calm";
import { NeedsCalm, NeedsSingleAside } from "./Calm";
import { fromLocalInput, localInput, READY_WHEN_MAX, snoozePresets, tomorrowAt, tooLong, useSnoozeSplit, wakeAt, wakeText } from "./snooze";
import { DictBox, MicButton, useDictSlot, useDictSlots, useOptionalDictation, useOptionalDictSnapshot } from "../voice/Voice";

export const REPLY_SLOT = "reply:";
const GONE = "gone";

const STRIP_ROOM = 240;
export const TILE_LIMIT = 4;

export function showAllFor(root: ParentNode, key: string): HTMLElement | null {
  const btn = root.querySelector<HTMLElement>('.nc-all[aria-expanded="false"]');
  return btn && (JSON.parse(btn.dataset.hidden ?? "[]") as string[]).includes(key) ? btn : null;
}

type Announce = (text: string) => void;

interface TileActs {
  reply: () => void;
  discuss: () => void;
  dismiss: () => void;
}

type BoxMode = DraftMode;
type TileSend = "answer" | "discuss" | "dismiss";

type ActsMap = Map<string, { current: TileActs }>;

type Slot = { key: string; card: PlacedCard; stale: boolean } | { key: string; gone: string; id: string; changed: boolean };

const quote = (s: string) => `“${s}”`;

const fullMessageLabel = (card: PlacedCard) => card.exception ? "Review exception" : "Full message";

function previewTarget(card: PlacedCard, text: string) {
  return card.exception?.scope.kind === "process" ? text.replace(/\b([0-9a-f]{7})[0-9a-f]{33}\b/gi, "$1…") : text;
}

export interface TileText {
  heading: string;
  marked: string;
  lead: string;
  rest: string;
  said: string;
}

export function tileText(card: PlacedCard, ask: Ask, title: string): TileText {
  if (card.exception) {
    const action = exceptionAction(card.exception);
    return { heading: "One-time exception", marked: "", lead: action, rest: plainWithUrls(card.exception.scope.reason), said: action };
  }
  const loose = looseTileSummary(card);
  if (loose) {
    return { heading: "", marked: "", lead: loose.lead, rest: loose.rest, said: `${loose.lead}. ${loose.rest}` };
  }
  const marked = title ? "" : splitLabel(rawLabel(card))?.title ?? "";
  const heading = title || plain(marked);
  const short = card.escalation ? escalationHead(card) : tileAsk(card, ask.ask || "");
  const lead = heading || short || ask.detail || card.id;
  const rest = heading ? short || (isMergeGate(card) ? "" : ask.detail) : "";
  return { heading, marked, lead, rest, said: heading ? rest : short || ask.detail };
}

export function boardPrUrl(board: BoardState, pill: TilePr & { tok: string }): string | null {
  const urls = new Set(tokPrs(refIndex(board), pill.tok).map((pr) => pr.url).filter((u) => pillTakes(pill, u)));
  return urls.size === 1 ? ([...urls][0] ?? null) : null;
}

export function ThreadLink({
  href,
  label,
  children,
  role,
  tabIndex,
  className,
  opt,
  onPicked,
  title,
  detail,
  ref,
  onFocus,
  onBlur,
}: {
  href: string;
  label: string;
  children: ReactNode;
  role?: "menuitem";
  tabIndex?: number;
  className?: string;
  opt?: number;
  onPicked?: () => void;
  title?: string;
  detail?: AnswerHandlers;
  ref?: Ref<HTMLAnchorElement>;
  onFocus?: (e: FocusEvent<HTMLAnchorElement>) => void;
  onBlur?: (e: FocusEvent<HTMLAnchorElement>) => void;
}) {
  const store = useBoardStore();
  const focus = (e: FocusEvent<HTMLAnchorElement>) => {
    detail?.onFocus(e);
    onFocus?.(e);
  };
  const blur = (e: FocusEvent<HTMLAnchorElement>) => {
    detail?.onBlur();
    onBlur?.(e);
  };
  const click = (e: MouseEvent<HTMLAnchorElement>) => {
    onPicked?.();
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    if (store.openThread(href)) e.preventDefault();
  };
  return (
    <a ref={ref} href={href} target="_blank" rel="noopener noreferrer" aria-label={label} title={title} role={role} tabIndex={tabIndex} className={className} data-opt={opt} {...detail} onFocus={focus} onBlur={blur} onClick={click}>
      {children}
    </a>
  );
}

type MenuItem = { key: string; label: string; icon: IconName; aria?: string; href?: string; disabled?: boolean; onSelect?: (from: HTMLElement) => void };

type Opener = MutableRefObject<((from: HTMLElement, key?: string) => void) | null>;

function MoreMenu({ name, items, onOpen, opener, onDigit }: { name: string; items: MenuItem[]; onOpen: (open: boolean) => void; opener?: Opener; onDigit?: (digit: string) => string | undefined }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const from = useRef<HTMLElement | null>(null);
  const want = useRef<string | undefined>(undefined);
  const mid = useId();
  useLayoutEffect(() => {
    if (!opener) return;
    opener.current = (el, key) => {
      from.current = el;
      want.current = key;
      setOpen(true);
    };
    return () => {
      opener.current = null;
    };
  }, [opener]);
  const fromButton = () => {
    from.current = null;
    want.current = undefined;
  };
  const anchor = () => {
    const f = from.current;
    return f?.isConnected && !f.hidden && !f.classList.contains("nc-over") ? f : btn.current;
  };

  const entries = () => [...(menu.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
  const close = (back: boolean) => {
    setOpen(false);
    if (back) anchor()?.focus();
  };

  const place = (): boolean => {
    const el = menu.current;
    const at = anchor();
    const b = at?.getBoundingClientRect();
    if (!el || !b) return false;
    const body = at?.closest(".pane-body")?.getBoundingClientRect();
    if (body && (b.bottom <= body.top || b.top >= body.bottom)) return false;
    const dock = dockSpan(at);
    if (offDock(b, dock)) return false;
    placeMenu(el, { x: Math.min(b.right, dock.right) - el.getBoundingClientRect().width, y: b.bottom + 4, above: b.top - 4 }, body?.bottom);
    return true;
  };

  useLayoutEffect(() => {
    if (!open) return;
    if (!place()) {
      anchor()?.scrollIntoView?.({ block: "nearest" });
      if (!place()) return setOpen(false);
    }
    const at = items.findIndex((it) => it.key === want.current);
    entries()[Math.max(0, at)]?.focus();
  }, [open]);

  const lose = () => {
    const had = !!menu.current?.contains(document.activeElement);
    setOpen(false);
    if (had) anchor()?.focus({ preventScroll: true });
  };

  const shape = items.map((it) => it.key).join(" ");
  useLayoutEffect(() => {
    if (!open) return;
    if (document.activeElement !== document.body) {
      if (!place()) lose();
      return;
    }
    setOpen(false);
    anchor()?.focus({ preventScroll: true });
  }, [shape]);

  useEffect(() => {
    if (!open || !btn.current || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(() => place() || lose());
    watchClips(watch, btn.current);
    return () => watch.disconnect();
  }, [open]);

  const told = useRef(onOpen);
  told.current = onOpen;
  useEffect(() => {
    if (!open) return;
    told.current(true);
    return () => told.current(false);
  }, [open]);

  useMenuDismiss(
    open,
    (t) => t instanceof Node && (!!menu.current?.contains(t) || !!btn.current?.contains(t)),
    close,
    () => place() || lose(),
  );

  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const all = entries();
    const at = all.indexOf(document.activeElement as HTMLElement);
    if (/^[1-9]$/.test(e.key) && singleKey(e.nativeEvent)) {
      e.preventDefault();
      const want = onDigit?.(e.key);
      const i = want === undefined ? -1 : items.findIndex((it) => it.key === want);
      if (i >= 0) all[i]?.focus();
      return;
    }
    const go = (i: number) => {
      e.preventDefault();
      all[(i + all.length) % all.length]?.focus();
    };
    if (e.key === "ArrowDown") go(at + 1);
    else if (e.key === "ArrowUp") go(at - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(all.length - 1);
    else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === "Tab") close(true);
  };

  const pick = (item: MenuItem) => {
    if (item.disabled) return;
    const at = anchor();
    at?.focus();
    setOpen(false);
    if (at) item.onSelect?.(at);
  };

  return (
    <span className="nc-more">
      <IconButton
        ref={btn}
        icon="more"
        label="More"
        name={`More for ${name}`}
        className="nc-btn nc-quiet nc-dots"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? mid : undefined}
        onClick={() => {
          fromButton();
          setOpen((o) => !o);
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" && !open) {
            e.preventDefault();
            fromButton();
            setOpen(true);
          }
        }}
      />
      {open
        ? createPortal(
            <div ref={menu} id={mid} role="menu" aria-label={`More for ${name}`} className="nc-menu" onKeyDown={keys}>
              {items.map((it) =>
                it.href ? (
                  <ThreadLink key={it.key} href={it.href} label={it.aria ?? it.label} role="menuitem" tabIndex={-1} onPicked={() => close(false)}>
                    <Icon name={it.icon} small />
                    {it.label}
                  </ThreadLink>
                ) : (
                  <button
                    key={it.key}
                    type="button"
                    role="menuitem"
                    tabIndex={-1}
                    aria-label={it.aria}
                    aria-disabled={it.disabled ? "true" : undefined}
                    onClick={() => pick(it)}
                  >
                    <Icon name={it.icon} small />
                    {it.label}
                  </button>
                ),
              )}
            </div>,
            document.body,
          )
        : null}
    </span>
  );
}

interface TileProps {
  card: PlacedCard;
  ask: Ask;
  send: CardSend | null;
  title: string;
  bottleneck: { text: string; target: InspectTarget } | null;
  offline: boolean;
  undoSecs: number;
  now: number;
  announce: Announce;
  openFull: (card: PlacedCard, from: HTMLElement) => void;
  acts: ActsMap;
  held: boolean;
  onMenu: (open: boolean) => void;
  stale?: boolean;
  group?: SameCause | null;
  behind?: Behind | null;
  longest?: boolean;
  onSent: (card: PlacedCard, answer: Answered) => void;
  onUndone: (key: string) => void;
}

interface Answered {
  kind: TileSend;
  text: string;
  url: string | null;
}

export function CauseLine({ group }: { group: SameCause }) {
  const filter = useBoardFilter();
  const cards = useBoard((s) => s.board?.cards);
  const hidden = (id: string) => {
    const c = filter.on ? cards?.find((x) => x.id === id) : undefined;
    return !!c && !filter.card(c);
  };
  return (
    <p className="nc-cause">
      <span className="nc-cause-text">Same cause: {group.cause}</span>
      <span className="nc-cause-cards">
        {group.others.length === 1 ? "Also waiting on it:" : `Also waiting on it (${group.others.length}):`} {group.others.map((id) => (
          <span key={id} className="nc-cause-card">
            <CardLink id={id} />
            {hidden(id) ? <span className="nc-cause-hidden">hidden by the filter</span> : null}
          </span>
        ))}
      </span>
    </p>
  );
}

const ANSWER_ROWS = 4;
const SHORT_ANSWER = 64;

type RowFit = { answers: number; run: boolean; clamp: number[] };
const ALL_FIT: RowFit = { answers: Number.POSITIVE_INFINITY, run: true, clamp: [] };

const sameFit = (a: RowFit, b: RowFit) => a.answers === b.answers && a.run === b.run && a.clamp.join() === b.clamp.join();

function roomFor(act: HTMLElement): number {
  const body = act.closest<HTMLElement>(".pane-body");
  const content = act.closest<HTMLElement>("[data-fit]");
  const first = content?.querySelector<HTMLElement>("[data-fit-row]");
  const item = act.closest<HTMLElement>("[data-fit-row]");
  if (!body?.dataset.room || !content || !first || !item) return Number.POSITIVE_INFINITY;
  const s = getComputedStyle(body);
  const above = first.getBoundingClientRect().top - content.getBoundingClientRect().top;
  const tools = item.querySelector(".nc-quick");
  const reserve = tools?.parentElement ? parseFloat(getComputedStyle(tools.parentElement).paddingBottom) || 0 : 0;
  const slack = reserve + (tools ? parseFloat(getComputedStyle(tools).marginTop) || 0 : 0);
  const asked = item.querySelector(".nc-asked");
  const before = asked?.previousElementSibling;
  const thread = asked && before ? asked.getBoundingClientRect().bottom - before.getBoundingClientRect().bottom : 0;
  const rest = item.getBoundingClientRect().height - act.getBoundingClientRect().height - slack - thread;
  return Number(body.dataset.room) - (parseFloat(s.paddingTop) || 0) - (parseFloat(s.paddingBottom) || 0) - above - rest - 1;
}

function fitRow(act: HTMLElement): RowFit {
  if (act.hasAttribute("data-compare")) return ALL_FIT;
  const opts = act.querySelector<HTMLElement>(":scope > .nc-opts");
  const tail = act.querySelector<HTMLElement>(":scope > .nc-tail");
  if (!tail || act.getBoundingClientRect().width <= 0) return ALL_FIT;
  const answers = opts ? [...opts.querySelectorAll<HTMLElement>(":scope > .nc-answer")] : [];
  const chip = opts?.querySelector<HTMLElement>(":scope > .nc-plus") ?? null;
  const run = tail.querySelector<HTMLElement>(':scope > [data-part="runbtn"]');
  const n = answers.length;
  const hid = chip?.hidden ?? false;
  if (chip) chip.hidden = false;
  act.classList.add("nc-measure");
  const show = (el: HTMLElement | null, on: boolean) => {
    if (el) el.style.display = on ? "" : "none";
  };
  const px = (v: string) => parseFloat(v) || 0;
  const face = answers[0] ? getComputedStyle(answers[0]) : null;
  const line = face ? px(face.lineHeight) : 0;
  const chrome = face ? px(face.paddingTop) + px(face.paddingBottom) + px(face.borderTopWidth) + px(face.borderBottomWidth) : 0;
  const row = face ? Math.max(px(face.minHeight), line + chrome) || answers[0]!.getBoundingClientRect().height : 0;
  const gapY = px(getComputedStyle(act).rowGap);
  const cut = line * (parseInt(getComputedStyle(answers[0]?.querySelector(".nc-opt-text") ?? act).webkitLineClamp) || 0) + chrome;
  const budget = Math.max(ANSWER_ROWS * row + (ANSWER_ROWS - 1) * gapY, cut + gapY + row);
  let reach = roomFor(act);
  const lay = (k: number, withRun: boolean) => {
    show(run, withRun);
    answers.forEach((a, i) => show(a, i < k));
    show(chip, k < n);
    const shown = [...answers.slice(0, k), ...(k < n && chip ? [chip] : [])];
    const rects = shown.map((el) => el.getBoundingClientRect());
    const span = rects.length ? Math.max(...rects.map((r) => r.bottom)) - Math.min(...rects.map((r) => r.top)) : 0;
    const box = act.getBoundingClientRect();
    const end = tail.getBoundingClientRect();
    return { fits: span <= budget + 0.5 && box.height <= reach + 0.5 && end.right <= box.right + 0.5, room: box.width - end.width, height: box.height };
  };
  if (n === 2 && Number.isFinite(reach) && answers.every((a) => a.hasAttribute("data-meaning"))) {
    reach = Math.max(reach, lay(1, false).height);
  }
  let k = n;
  while (k > 1 && !lay(k, false).fits) k--;
  const bare = lay(k, false);
  const full = run ? lay(k, true) : bare;
  const gap = parseFloat(getComputedStyle(act).columnGap) || 0;
  const withRun = !run || (full.fits && full.room >= SHORT_ANSWER + gap - 0.5);
  if (run && !withRun) lay(k, false);
  const clamp = answers.flatMap((a, i) => (i < k && textClipped(a.querySelector(".nc-opt-text")) ? [i] : []));
  for (const el of [...answers, chip, run]) show(el, true);
  act.classList.remove("nc-measure");
  if (chip) chip.hidden = hid;
  return { answers: k, run: withRun, clamp };
}

function useRowFit(act: { current: HTMLElement | null }, shape: string): RowFit {
  const [fit, setFit] = useState(ALL_FIT);
  useLayoutEffect(() => {
    const row = act.current;
    if (!row) return setFit(ALL_FIT);
    let live = true;
    const measure = () => {
      if (!live) return;
      const next = fitRow(row);
      setFit((was) => (sameFit(was, next) ? was : next));
    };
    measure();
    const now = () => flushSync(measure);
    const watch = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(now);
    watch?.observe(row);
    const item = row.closest("[data-fit-row]");
    if (item) watch?.observe(item);
    const body = row.closest(".pane-body");
    body?.addEventListener(ROOM_EVENT, now);
    const tail = row.querySelector(":scope > .nc-tail");
    if (tail) watch?.observe(tail);
    void document.fonts?.ready.then(now);
    return () => {
      live = false;
      watch?.disconnect();
      body?.removeEventListener(ROOM_EVENT, now);
    };
  }, [act, shape]);
  return fit;
}

function heightBelowTools(tile: HTMLElement): number {
  const body = tile.querySelector<HTMLElement>(":scope > .nc-body");
  if (!body?.offsetHeight || !tile.lastElementChild) return 0;
  return tile.lastElementChild.getBoundingClientRect().bottom - body.getBoundingClientRect().bottom;
}

function levelRows(root: HTMLElement) {
  if (!root.offsetParent) return;
  const rows = new Map<number, HTMLElement[]>();
  for (const line of root.querySelectorAll<HTMLElement>(".nc-list > .nc-item .nc-line")) {
    const top = line.closest<HTMLElement>(".nc-item")?.offsetTop ?? 0;
    rows.set(top, [...(rows.get(top) ?? []), line]);
  }
  const height = (el: Element | null | undefined) => el?.getBoundingClientRect().height ?? 0;
  for (const row of rows.values()) {
    const offsets = row.map(line => {
      const tile = line.parentElement!;
      return line.getBoundingClientRect().top - tile.getBoundingClientRect().top + (parseFloat(getComputedStyle(tile).rowGap) || 0);
    });
    const tall = Math.max(...row.map((line, i) => offsets[i]! + height(line.firstElementChild)));
    const below = row.map(line => heightBelowTools(line.parentElement!));
    const deepest = Math.max(...below);
    for (const [i, line] of row.entries()) {
      const h = row.length > 1 ? `${tall - offsets[i]!}px` : "";
      if (line.style.minHeight !== h) line.style.minHeight = h;
      const body = line.parentElement!.querySelector<HTMLElement>(":scope > .nc-body");
      const reserve = deepest - below[i]! > 0.5 ? `${deepest - below[i]!}px` : "";
      if (body && body.style.paddingBottom !== reserve) body.style.paddingBottom = reserve;
    }
  }
}

interface Leveler {
  watch: ResizeObserver;
  seen: Set<Element>;
  frame: number;
  root: HTMLElement | null;
}

function useLevelRows(pane: { current: HTMLElement | null }) {
  const at = useRef<Leveler | null>(null);
  useLayoutEffect(() => {
    const root = pane.current;
    if (!root || typeof ResizeObserver === "undefined") return;
    const soon = () => {
      const s = at.current;
      if (!s || s.frame) return;
      s.frame = requestAnimationFrame(() => {
        s.frame = 0;
        if (s.root) levelRows(s.root);
      });
    };
    const s = (at.current ??= { watch: new ResizeObserver(soon), seen: new Set(), frame: 0, root });
    s.root = root;
    for (const el of s.seen) {
      if (el.isConnected) continue;
      s.watch.unobserve(el);
      s.seen.delete(el);
    }
    for (const el of root.querySelectorAll(".nc-target-in, .nc-item :is(.nc-top, .nc-body, .nc-clarify, .nc-asked)")) {
      if (s.seen.has(el)) continue;
      s.seen.add(el);
      s.watch.observe(el);
    }
    soon();
  });
  useEffect(
    () => () => {
      const s = at.current;
      if (!s) return;
      s.watch.disconnect();
      cancelAnimationFrame(s.frame);
    },
    [],
  );
}

function useDecision(card: PlacedCard, glance = false) {
  const preview = glance ? glanceRequest(card) : null;
  const context = preview?.context ?? card;
  const pill = tilePr(context, preview?.raw);
  const pillUrl = useBoard((s) => (pill?.tok && !pill.url && s.board ? boardPrUrl(s.board, { ...pill, tok: pill.tok }) : null));
  const tree = useBoard((s) => s.board?.tree);
  const result = decisionOf(context, pill, tree ?? [], pillUrl, preview?.raw);
  const parentIssue = !glance && tree && result.change ? ticketOf(card, tree)?.issue : null;
  return { ...result, parentIssue, request: preview?.text ?? null };
}

const ASK_VERB: Readonly<Record<AskKind, string>> = { approve: "Approve", choose: "Choose", provide: "Provide", unblock: "Unblock" };
const REPLY_WITH: Readonly<Record<AskKind, string>> = {
  approve: "Reply with a yes or no",
  choose: "Reply with your choice",
  provide: "Reply with what it needs",
  unblock: "Reply with a way forward",
};

function JumpLabel({ card, now, title }: { card: PlacedCard; now: number; title: string }) {
  const decision = useDecision(card);
  const sense = useSense();
  const sensed = sense?.asks[card.id];
  const reviewing = card.kind === "gate" && /\bopen review findings?\b/i.test(card.text);
  const known = card.exception
    ? "Review exception"
    : tileKind(card) ?? (isMergeGate(card) ? "Merge" : sensed ? ASK_VERB[sensed] : reviewing ? "Review" : card.options.length > 1 ? "Choose" : "Reply");
  const about = card.exception ? exceptionAction(card.exception) : tileText(card, parseAsk(card, true), title).heading;
  const target = decision.target ?? `Check target · ${card.label || card.id}`;
  const glance = useGlance();
  const tree = useBoard((s) => (glance ? null : s.board?.tree));
  const verdict = useDecisionFacts(card, decision.url, tree)?.verdict;
  const icon = isFail(card) ? "blocker" : !decision.sure ? "warning" : card.kind === "report" ? "report" : "gate";
  return (
    <>
      <span className="sr">{`Go to ${known} ${target}${about ? `, ${about}` : ""}, ${cardName(card)}${verdict && decision.sure ? `. ${verdict.word}` : ""}`}</span>
      {verdict && decision.sure ? (
        <span className="nc-jump-kind" aria-hidden="true">
          <VerdictMark verdict={verdict} />
        </span>
      ) : (
        <span className="nc-jump-kind" data-tone={toneOf(card)} aria-hidden="true">
          <Icon name={icon} small />
          {known}
        </span>
      )}
      {about ? (
        <span className="nc-jump-about" aria-hidden="true">
          <TaskTitle text={about} />
        </span>
      ) : null}
      <span className="nc-jump-target" data-with={about ? "" : undefined} data-exception={card.exception ? "" : undefined} aria-hidden="true">
        {card.exception ? previewTarget(card, target) : about && decision.sure ? target.replace(/^issue /, "") : target}
      </span>
      <span className="nc-jump-age num">{age(card.at, now)}</span>
      <Icon name="chevron" small />
    </>
  );
}

function glanceQuestion(card: PlacedCard, decision: ReturnType<typeof useDecision>) {
  if (decision.request) return plain(decision.request);
  const text = tileText(card, parseAsk(card, true), "");
  if (card.exception) return text.said;
  const said = text.said || (isMergeGate(card) ? decision.text : text.heading ? "" : text.lead);
  return said ? plain(said) : text.heading;
}

export function RequestPreview({ card, now, initiative, arrived, brief }: { card: PlacedCard; now: number; initiative?: string; arrived?: boolean; brief?: boolean }) {
  const decision = useDecision(card, true);
  const question = glanceQuestion(card, decision);
  const action = brief && card.kind === "gate" && !card.options?.length ? requestIntent(question) : question;
  const target = decision.target?.replace(/^issue /, "") ?? (decision.request ? decision.text : `Check target · ${card.label || card.id}`);
  return (
    <>
      <span className="pg-meta">
        <Icon name={isFail(card) ? "blocker" : "ask"} small />
        {arrived ? <em className="pg-new">New</em> : null}
        <b>{target}</b>
        {initiative ? <span title={initiative}>{initiative}</span> : null}
        <time dateTime={card.at}>{age(card.at, now)}</time>
      </span>
      <strong title={action !== question ? question : undefined}>{action}</strong>
      <Icon name="chevron" small />
    </>
  );
}

function DecisionJump({ slot, now, title, jump }: { slot: Slot; now: number; title: string; jump: (key: string, from: HTMLElement) => void }) {
  const button = useRef<HTMLButtonElement>(null);
  const height = useRef(0);
  const card = "card" in slot && !slot.stale ? slot.card : null;
  useLayoutEffect(() => {
    if (card && button.current?.offsetHeight) height.current = button.current.offsetHeight;
  });
  return (
    <button
      type="button"
      ref={button}
      className={card ? "nc-jump" : "nc-jump-gone"}
      data-fit-row=""
      data-jump-card={card?.id}
      data-jump-key={slot.key}
      onClick={card ? (e) => jump(slot.key, e.currentTarget) : undefined}
      aria-disabled={card ? undefined : true}
      style={!card && height.current ? { minHeight: height.current } : undefined}
    >
      {card ? <JumpLabel card={card} now={now} title={title} /> : "gone" in slot ? slot.gone : "Decision changed"}
    </button>
  );
}

export function restoreJumpFocus(pane: HTMLElement, key: string): boolean {
  if (document.activeElement !== document.body) return true;
  const jump = [...pane.querySelectorAll<HTMLElement>("[data-jump-key]")].find((el) => el.dataset.jumpKey === key);
  const tile = itemsOf(pane.querySelector(".nc-list")).find((el) => el.dataset.key === key);
  const target = jump ?? tile?.querySelector<HTMLElement>("article.nc, .nc-gone") ?? pane.querySelector<HTMLElement>(".nc-all, .all-clear, .nc-none");
  if (target) focusStop(target);
  return !!target;
}

function useDecisionColumns(pane: { current: HTMLElement | null }, enabled: boolean) {
  const [columns, setColumns] = useState(1);
  useLayoutEffect(() => {
    const el = pane.current;
    if (!el || !enabled || typeof ResizeObserver === "undefined") return;
    const size = () => {
      if (!el.offsetParent) return;
      const tiles = itemsOf(el.querySelector(".nc-list"));
      setColumns(tiles.filter((item) => item.offsetTop === tiles[0]?.offsetTop).length);
    };
    size();
    const measure = () => {
      const active = document.activeElement;
      const key = active instanceof HTMLElement && el.contains(active) ? active.dataset.jumpKey : null;
      flushSync(size);
      if (key) restoreJumpFocus(el, key);
    };
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    const body = el.closest(".pane-body");
    body?.addEventListener(ROOM_EVENT, measure);
    return () => {
      watch.disconnect();
      body?.removeEventListener(ROOM_EVENT, measure);
    };
  }, [enabled, pane]);
  return columns;
}

const PIN_COVER = 8;

function revealFocus(pane: HTMLElement) {
  const active = document.activeElement;
  if (active instanceof HTMLElement && pane.contains(active) && !active.closest(".nc-inline-next")) active.scrollIntoView({ block: "nearest" });
}

type NextPlacement = "inline" | "pinned" | "shortcut";

function useNextPlacement(pane: { current: HTMLElement | null }, enabled: boolean): NextPlacement {
  const [placement, setPlacement] = useState<NextPlacement>("inline");
  useLayoutEffect(() => {
    const el = pane.current;
    const body = el?.closest<HTMLElement>(".pane-body");
    if (!el || !body || !enabled || typeof ResizeObserver === "undefined") return setPlacement("inline");
    let live = true;
    let shown: NextPlacement | null = null;
    let sync = false;
    const decide = (next: NextPlacement, cover = 0) => {
      if (next === "pinned") body.style.scrollPaddingBottom = `${Math.ceil(cover)}px`;
      else body.style.removeProperty("scroll-padding-bottom");
      if (next === shown) return;
      shown = next;
      if (sync) flushSync(() => setPlacement(next));
      else setPlacement(next);
    };
    const measure = () => {
      const list = el.querySelector<HTMLElement>(".nc-list");
      const next = list?.querySelector<HTMLElement>(":scope > .nc-inline-next");
      const tiles = itemsOf(list);
      const lead = tiles.filter((item) => item.offsetTop === tiles[0]?.offsetTop);
      if (!list || !next || !lead.length || !el.offsetParent || body.closest(".phone-pane")) return decide("inline");
      const s = getComputedStyle(body);
      const padTop = parseFloat(s.paddingTop) || 0;
      const padBottom = parseFloat(s.paddingBottom) || 0;
      const origin = layoutTop(el) - padTop;
      const below = (els: HTMLElement[]) => Math.max(0, ...els.map((e) => layoutTop(e) + e.offsetHeight - origin));
      const limit = body.clientHeight - padBottom;
      const room = next.offsetHeight + (parseFloat(getComputedStyle(list).rowGap) || 0);
      const keeps = lead.flatMap((item) => [...item.querySelectorAll<HTMLElement>("[data-fit-keep], .nc-quick")]);
      const bodies = lead.flatMap((item) => [...item.querySelectorAll<HTMLElement>(".nc-body")]);
      for (const item of [...lead, ...keeps, ...bodies]) watch.observe(item);
      if (below(lead) + room <= limit + 0.5) decide("inline");
      else if (below(keeps) + room <= limit + 0.5) decide("pinned", next.offsetHeight + (parseFloat(getComputedStyle(next).marginBottom) || 0) + PIN_COVER + padBottom);
      else decide("shortcut");
      if (list.dataset.pin !== undefined) revealFocus(el);
    };
    const now = () => {
      if (live) measure();
    };
    const watch = new ResizeObserver(now);
    measure();
    sync = true;
    watch.observe(el);
    watch.observe(body);
    void document.fonts?.ready.then(now);
    return () => {
      live = false;
      watch.disconnect();
      body.style.removeProperty("scroll-padding-bottom");
    };
  }, [enabled, pane]);
  const on = enabled && placement === "pinned";
  useLayoutEffect(() => {
    if (on && pane.current) revealFocus(pane.current);
  }, [on, pane]);
  return enabled ? placement : "inline";
}

function runTarget(run: RunCard): RunTarget {
  return run.site && run.key ? { kind: "map", site: run.site, key: run.key } : { kind: "epic", epic: run.epic };
}

function runOpts(card: PlacedCard) {
  return {
    card: { id: card.id, at: card.at, token: card.token },
    ...(card.run?.project ? { project: card.run.project } : {}),
  };
}

function runAria(run: RunCard, label: string | null | undefined): string {
  return run.site && run.key
    ? `Preview the run over ${label || run.key}'s children`
    : `Preview the run over ${label || "the epic"}'s sub-issues`;
}

function NeedsTile({ card, ask, send, title, bottleneck, offline, undoSecs, now, announce, openFull, acts, held, onMenu, stale = false, group = null, behind = null, longest = false, onSent, onUndone }: TileProps) {
  const store = useBoardStore();
  const dict = useOptionalDictation();
  const dictSnap = useOptionalDictSnapshot();
  const key = cardKey(card);
  const slot = REPLY_SLOT + key;
  const dictating = dictSnap.session?.slot === slot || !!dictSnap.notes[slot];
  const [draft, setDraftText] = useState(() => store.draft(key));
  const [box, setBox] = useState<BoxMode | null>(() => (draft === "" ? null : discussable(card) ? store.draftMode(key) : "reply"));
  const replying = box !== null;
  const asking = box === "discuss";
  useEffect(() => {
    if (replying) void dict?.probe(false);
  }, [replying, dict]);
  const root = useRef<HTMLElement>(null);
  const { current: inspected, inspect } = useInspector();
  const openRun = useOpenRun();
  const target = { kind: "card", key: card.id } as const;
  const openDetails = (e: MouseEvent<HTMLElement>) => {
    if (stale || e.defaultPrevented || e.button !== 0 || (e.target as HTMLElement).closest("a, button")) return;
    inspect(target, root.current);
  };
  const phase = useRef(send?.phase ?? null);
  const flown = useRef(false);
  const undoBtn = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const refocus = useRef<"undo" | "act" | "reply" | null>(null);
  const owns = useRef(false);
  const tone = toneOf(card);
  const who = card.label ?? card.id;
  const name = cardName(card);
  const waiting = send !== null && send.phase !== "failed";
  const blocked = offline || waiting || stale;
  const canDiscuss = discussable(card);
  const clarify = useBoard((s) => s.clarify.find((c) => c.key === key && c.inst === cardInstance(card)) ?? null);
  const options = answerable(card) ? cardOptions(stale ? { ...card, link: null } : card) : [];
  const primary = options.length === 0 && card.kind !== "report" && !!card.ticket;
  const wanted = useSense()?.asks[card.id];
  const replyWith = wanted ? REPLY_WITH[wanted] : "Reply with decision";
  const showDismiss = !!card.loosePr && dismissable(card);
  const tkey = tileKey(card.label);
  const kind = tileKind(card);
  const previewKey = useContext(GlanceOverviewSlot)?.previewKey;
  const glance = useGlance() || key === previewKey;
  const decision = useDecision(card, glance);
  const { request } = decision;
  const { heading, marked, lead, rest } = tileText(card, ask, title);
  const headline = marked || lead;
  const bare = heading ? taskTitle(headline) : lead;
  const cut = bare !== headline && headline.endsWith(bare) ? headline.length - bare.length : 0;
  const inline = (text: string) => (heading && !marked ? text : <RefText text={text} />);
  const evidence = request ? evidenceRefs(card, request) : rest;
  const actHeight = useRef(0);
  const actBox = useRef<HTMLDivElement>(null);
  const openMore: Opener = useRef(null);
  const [chipOpen, setChipOpen] = useState(false);
  const rowFit = useRowFit(actBox, `${waiting}\n${primary}\n${showDismiss}\n${card.loosePr?.action ?? ""}\n${card.loosePr?.reason ?? ""}\n${card.run?.epic ?? ""}\n${options.join("\n")}`);
  const fit = rowFit.answers;
  const optWhys = useAnswerWhy(options, card.text, stale ? null : card.handle, store.readMessage);
  const detail = useAnswerDetail({
    options,
    why: optWhys,
    live: !waiting && !stale,
    confirmName: (o) => `Send ${quote(optText(o, card.options))} to ${who}?`,
    announce,
    home: () => root.current,
    onSend: (o) => start("answer", o),
  });
  useEffect(() => {
    if (rowFit.clamp.length && !waiting) optWhys.prefetch();
  });
  const answerClass = (i: number) => `nc-btn nc-answer${i >= fit ? " nc-over" : rowFit.clamp.includes(i) ? " nc-clamp" : ""}`;
  const over = options.slice(fit);
  const runOver = !rowFit.run && !!card.run?.epic;
  const [whole, setWhole] = useState(false);
  const [editFor, setEditFor] = useState<CardSend | null>(null);
  const [, redraw] = useReducer((x: number) => x + 1, 0);
  const failed = send?.phase === "failed" ? send : null;
  const parked = held && !!failed && editFor !== failed;
  useLayoutEffect(() => {
    if (failed && !held) setEditFor(failed);
  }, [failed, held]);
  const earlier = store.keptDrafts().find((d) => d.id === card.id && d.key !== key);
  const [snoozing, setSnoozing] = useState(false);
  const [snoozeErr, setSnoozeErr] = useState("");
  const snoozeSending = useBoard((s) => s.snoozeBusy.includes(key));
  const snoozeAt = useRef<HTMLInputElement>(null);
  const snoozeWhy = useRef<HTMLInputElement>(null);
  const holdFor = useRef(onMenu);
  holdFor.current = onMenu;
  useEffect(() => {
    if (!snoozing) return;
    holdFor.current(true);
    snoozeAt.current?.focus();
    return () => holdFor.current(false);
  }, [snoozing]);

  const setDraft = (value: string, mode: BoxMode = box ?? "reply") => {
    setDraftText(value);
    store.setDraft(key, value, `${who}, ${quote(heading && !rest ? lead : plain(rest || lead))}`, mode);
  };

  const useEarlier = () => {
    if (!earlier || stale) return;
    const mode = canDiscuss ? (box ?? store.draftMode(earlier.key)) : "reply";
    store.setDraft(earlier.key, "");
    setDraft(earlier.text, mode);
    refocus.current = "reply";
    setBox(mode);
  };

  const dropEarlier = () => {
    if (!earlier || stale) return;
    store.setDraft(earlier.key, "");
    announce(`Discarded your earlier draft for ${who}.`);
    redraw();
  };

  useLayoutEffect(() => {
    const was = phase.current;
    phase.current = send?.phase ?? null;
    const lost = !document.activeElement || document.activeElement === document.body;
    if ((was === "waiting" || was === "sending") && send?.phase !== was && owns.current && lost && !refocus.current) {
      const reply = send?.phase === "failed" ? root.current?.querySelector<HTMLElement>(".nc-act button") : null;
      (reply ?? root.current)?.focus({ preventScroll: true });
      owns.current = false;
    }
    if (!send || send.phase === "failed") owns.current = false;
    if (send?.phase === "sending") flown.current = true;
    else if (send) flown.current = false;
    else if (flown.current && store.draft(key) === "") {
      flown.current = false;
      if (draft) setDraftText("");
      setBox(null);
    }
  });

  useLayoutEffect(() => {
    const want = refocus.current;
    if (!want) return;
    refocus.current = null;
    if (want === "undo") undoBtn.current?.focus();
    else if (want === "reply") input.current?.focus();
    else root.current?.querySelector<HTMLElement>(".nc-act button")?.focus();
  });

  const start = (kind: TileSend, text: string, confirm?: string) => {
    if (blocked) return;
    if (kind === "answer" && card.run?.site && card.run.key && card.run.project && text.trim().toLowerCase() === "start run") {
      openRun(runTarget(card.run), null, runOpts(card));
      return;
    }
    actHeight.current = root.current?.querySelector<HTMLElement>(".nc-act")?.getBoundingClientRect().height ?? 0;
    setWhole(false);
    const pending = kind === "answer" ? store.answerCard(card, text, confirm) : kind === "discuss" ? store.discussCard(card, text, confirm) : store.dismissCard(card);
    if (!pending) return;
    void pending.then((o) => {
      if (o.status === "sent") onSent(card, { kind, text, url: decision.url });
    });
    if (root.current?.contains(document.activeElement) || document.activeElement === document.body) refocus.current = "undo";
    const secs = `${undoSecs} ${undoSecs === 1 ? "second" : "seconds"}`;
    const doing = kind === "dismiss" ? `Dismissing ${card.id}` : kind === "discuss" ? `Asking ${who} ${quote(text)}` : `Sending ${quote(answerText(card, text))} to ${who}`;
    announce(`${doing} in ${secs}. Undo to cancel.`);
  };

  const undo = () => {
    if (!store.undo(key)) return;
    onUndone(key);
    refocus.current = "act";
    announce(`Cancelled. Nothing was sent for ${card.id}.`);
  };

  const openBox = (mode: BoxMode) => {
    if (!replyable(card) || (mode === "discuss" && !canDiscuss)) return;
    if (failed) setEditFor(failed);
    setBox(mode);
    if (draft) store.setDraft(key, draft, undefined, mode);
    if (input.current) {
      input.current.focus();
      return;
    }
    refocus.current = "reply";
  };
  const openReply = () => openBox("reply");
  const openDiscuss = () => openBox("discuss");

  const snooze = async (until: number, readyWhen = "") => {
    const ok = await store.snoozeCard(card, until, readyWhen);
    if (ok) announce(`Snoozed ${who}. It wakes ${wakeText(until, Date.now())}.`);
    return ok;
  };
  const openSnooze = () => {
    if (blocked) return;
    setSnoozeErr("");
    setSnoozing(true);
  };
  const closeSnooze = () => {
    if (snoozeSending) return;
    setSnoozing(false);
    setSnoozeErr("");
    root.current?.querySelector<HTMLElement>(".nc-dots")?.focus();
  };
  const submitSnooze = (e: FormEvent) => {
    e.preventDefault();
    if (blocked || snoozeSending) return;
    const until = fromLocalInput(snoozeAt.current?.value ?? "");
    const note = snoozeWhy.current?.value ?? "";
    let bad = "";
    let field = snoozeAt;
    if (until === null) bad = "Pick a date and time that exists on your clock.";
    else if (until <= Date.now()) bad = "Pick a time later than now.";
    else if (tooLong(note)) {
      bad = `Keep the note to ${READY_WHEN_MAX} characters.`;
      field = snoozeWhy;
    }
    if (bad || until === null) {
      setSnoozeErr(bad);
      field.current?.focus();
      return;
    }
    setSnoozeErr("");
    void snooze(until, note).then((ok) => {
      if (!ok) return setSnoozeErr("The board did not snooze it. Change the time or try again.");
      const form = root.current?.querySelector(".nc-snooze");
      const inside = !!form && form.contains(document.activeElement);
      setSnoozing(false);
      if (inside) root.current?.querySelector<HTMLElement>(".nc-dots")?.focus();
    });
  };

  const later = useRef<BoxMode | null>(null);
  const send_ = (mode: BoxMode = box ?? "reply") => {
    const text = (input.current?.value ?? draft).trim();
    if (text && replyable(card)) start(mode === "discuss" ? "discuss" : "answer", text);
  };

  const openReplyNow = useRef(openReply);
  openReplyNow.current = openReply;
  const openDiscussNow = useRef(openDiscuss);
  openDiscussNow.current = openDiscuss;
  const openOver = (from: HTMLElement, key?: string) => {
    setChipOpen(true);
    openMore.current?.(from, key);
  };
  const pickOptNow = useRef((_: string) => {});
  pickOptNow.current = (n) => {
    const o = over.find((x) => String(optNo(card, x)) === n);
    const chip = root.current?.querySelector<HTMLElement>(".nc-plus");
    if (o && chip) openOver(chip, `opt:${o}`);
  };
  const dropped = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const tile = root.current;
    if (!tile) return;
    const out = (e: globalThis.FocusEvent) => {
      if (e.relatedTarget || !(e.target instanceof HTMLElement)) return;
      const el = e.target;
      dropped.current = el;
      queueMicrotask(() => {
        if (dropped.current === el) dropped.current = null;
      });
    };
    tile.addEventListener("focusout", out);
    return () => tile.removeEventListener("focusout", out);
  }, []);
  useLayoutEffect(() => {
    const tile = root.current;
    const now = document.activeElement;
    const a = now instanceof HTMLElement && tile?.contains(now) ? now : !now || now === document.body ? dropped.current : null;
    if (!a || !tile?.contains(a) || !(a.hidden || a.classList.contains("nc-over"))) return;
    const to = a.closest(".nc-tail")
      ? tile.querySelector<HTMLElement>(".nc-dots")
      : a.hidden
        ? tile.querySelector<HTMLElement>(".nc-opts > .nc-answer:not(.nc-over)")
        : tile.querySelector<HTMLElement>(".nc-plus:not([hidden])");
    (to ?? tile.querySelector<HTMLElement>(".nc-dots"))?.focus({ preventScroll: true });
  });
  const self = useRef<TileActs>({ reply: openReply, discuss: openDiscuss, dismiss: () => start("dismiss", "") });
  self.current = { reply: openReply, discuss: openDiscuss, dismiss: () => start("dismiss", "") };
  useEffect(() => {
    if (stale) return;
    acts.set(key, self);
    return () => {
      if (acts.get(key) === self) acts.delete(key);
    };
  }, [acts, key, stale]);
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const on = () => openReplyNow.current();
    const ask = () => openDiscussNow.current();
    const opt = (e: Event) => pickOptNow.current(String((e as CustomEvent<unknown>).detail));
    el.addEventListener(REPLY_EVENT, on);
    el.addEventListener(DISCUSS_EVENT, ask);
    el.addEventListener(OPT_EVENT, opt);
    return () => {
      el.removeEventListener(REPLY_EVENT, on);
      el.removeEventListener(DISCUSS_EVENT, ask);
      el.removeEventListener(OPT_EVENT, opt);
    };
  }, []);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (dict?.submitLater(slot)) {
      later.current = box;
      return;
    }
    send_();
  };

  useDictSlot(slot, {
    label: asking ? `Dictate a question about ${name}` : `Dictate a reply to ${name}`,
    later: "Sends once the text is in.",
    read: () => {
      const f = input.current;
      if (!f) return null;
      const n = f.value.length;
      const a = typeof f.selectionStart === "number" ? Math.min(f.selectionStart, n) : n;
      const b = typeof f.selectionEnd === "number" ? Math.min(Math.max(f.selectionEnd, a), n) : a;
      return { value: f.value, start: a, end: b };
    },
    write: (v, c) => {
      const f = input.current;
      if (f) {
        f.value = v;
        f.setSelectionRange(c, c);
      }
      setDraft(v);
    },
    submit: () => {
      const mode = later.current ?? box ?? "reply";
      later.current = null;
      if (mode !== box) {
        setBox(mode);
        store.setDraft(key, store.draft(key), undefined, mode);
      }
      send_(mode);
    },
    focus: () => input.current?.focus(),
    holds: (el) => !!root.current?.contains(el),
    inst: () => {
      const now = store.getState().board?.cards.find((c) => c.id === card.id);
      return now ? cardInstance(now) : GONE;
    },
    blocked: () => (stale ? "this decision changed or closed" : replyable(card) ? "" : "this card has no ticket to answer"),
  });

  const escape = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== "Escape" || draft || dictating) return;
    e.preventDefault();
    e.stopPropagation();
    setBox(null);
    root.current?.querySelector<HTMLElement>(".nc-act button")?.focus();
  };

  const threadHref = safeUrl(card.link);
  const link = stale ? null : threadHref;
  const threadText = card.worker ? `Open ${card.worker.label}` : "Open the thread";
  const threadName = `Open thread ${card.worker?.label ?? card.label ?? ""} for ${card.id}`;
  const review = ask.link && safeUrl(ask.link.href) ? ask.link : null;
  const sent = send?.phase === "sent";
  const said = send ? answerText(card, send.text) : "";
  const what = !send
    ? ""
    : send.kind === "dismiss"
      ? `${sent ? "Dismissed" : "Dismissing"} ${card.id}`
      : send.kind === "discuss"
        ? `${sent ? "Asked" : "Asking"} ${who} ${quote(send.text)}`
        : card.loosePr
          ? `${sent ? "Started" : "Starting"} ${quote(said)} for ${card.loosePr.repo}#${card.loosePr.number}`
          : `${sent ? "Sent" : "Sending"} ${quote(said)} to ${who}`;
  const undoName = !send ? "" : send.kind === "dismiss" ? `dismiss of ${card.id}` : `${send.kind === "discuss" ? "question" : "reply"} ${quote(said)} to ${card.id}`;

  const fullLabel = fullMessageLabel(card);
  const items: MenuItem[] = [
    ...over.map((o): MenuItem =>
      opensThread(card, o) && link
        ? { key: `opt:${o}`, label: optText(o, card.options), icon: "open", aria: `${optText(o, card.options)}, ${name}`, href: link }
        : { key: `opt:${o}`, label: optText(o, card.options), icon: "reply", aria: `${optText(o, card.options)}, reply to ${name}`, disabled: blocked, onSelect: () => start("answer", o) },
    ),
    ...(runOver && card.run ? [{ key: "run", label: "Preview run…", icon: "runs" as const, aria: runAria(card.run, card.label), disabled: blocked, onSelect: (from: HTMLElement) => card.run && openRun(runTarget(card.run), from, runOpts(card)) }] : []),
    { key: "full", label: fullLabel, icon: "message", aria: `${fullLabel} for ${name}`, disabled: stale, onSelect: (from) => openFull(card, from) },
    ...(review ? [{ key: "review", label: review.text, icon: "prs" as const, aria: `${review.text} for ${name}`, href: review.href }] : []),
    ...(link ? [{ key: "thread", label: threadText, icon: "open" as const, aria: threadName, href: link }] : []),
    ...(replyable(card) ? [{ key: "reply", label: "Reply in your own words", icon: "reply" as const, aria: `Reply in your own words to ${name}`, onSelect: openReply }] : []),
    ...(canDiscuss ? [{ key: "discuss", label: "Discuss this card", icon: "discuss" as const, aria: `Discuss ${name}`, disabled: stale, onSelect: openDiscuss }] : []),
    ...snoozePresets(now).map((p): MenuItem => ({ key: p.key, label: p.label, icon: "snooze", aria: `${p.label}, ${name}`, disabled: blocked || snoozeSending, onSelect: () => void snooze(p.until(Date.now())) })),
    { key: "snooze:custom", label: "Snooze until…", icon: "snooze", aria: `Snooze ${name} until a time you pick`, disabled: blocked || snoozeSending, onSelect: openSnooze },
    ...(dismissable(card) ? [{ key: "dismiss", label: "Dismiss", icon: "dismiss" as const, aria: `Dismiss ${name}`, disabled: blocked, onSelect: () => start("dismiss", "") }] : []),
  ];

  const board = useBoard((s) => (glance && !card.exception ? null : s.board?.tree));
  const facts = useDecisionFacts(card, decision.url, board);
  const brief = !!card.exception || (!glance && !!heading && decision.sure && !card.loosePr && !card.escalation);
  const shortTools = brief && !bottleneck;
  const phoneTools = useContext(PhoneTabsContext) && shortTools;
  const source = brief && !card.exception && !stale && review && review.href !== link && !decision.change && decision.target
    ? decisionSource(card.text, review, decision.target) : null;
  const proof = brief && !parked;
  const context = brief && decision.target ? decisionNote(card, ask, decision.target, evidence) : evidence;
  const reviewPrompt = proof && !request && options.length === 2 ? reviewChoices(card, decision.target) : null;
  const simple = !reviewPrompt && proof && options.length === 2 && !waiting ? choiceMeanings(card, context, decision.target) : null;
  const pair = reviewPrompt ?? simple;
  const note = reviewPrompt ? bare : simple?.note ?? context;
  const verdict = brief && facts ? facts.verdict : null;
  const lift = !!verdict && !card.run?.epic;
  const fates = verdict ? options.map((o) => fateOf(card, o)) : [];
  const forked = new Set(fates).size > 1;
  const optionLabel = (o: string) => brief && isFail(card) && o === "drop" && /^Retry,? or drop the ticket\?$/i.test(evidence) ? "Drop ticket" : optText(o, card.options);
  const head = context !== evidence && /^Head [0-9a-f]{7,40}$/i.test(note);
  const repeats = brief && tkey && decision.target?.startsWith("issue ") && (decision.target === `issue ${tkey.repo}${tkey.num}` || decision.target.endsWith(`/${tkey.repo}${tkey.num}`));
  const parent = brief && tkey?.repo && typeof card.repo === "string"
    && decision.parentIssue === `${card.repo}${tkey.num}` && card.repo.split("/").at(-1) === tkey.repo;
  const subject = card.exception ? (
    <span className="nc-title nc-open" title={lead} dir="auto">{lead}</span>
  ) : !request || heading ? (
    <RefTab.Provider value={-1}>
      <span className="nc-title nc-open" data-loose={card.loosePr ? "" : undefined} title={heading ? lead : plain(card.text)} onClick={brief ? undefined : openDetails}>
        {cut ? <span className="sr">{headline.slice(0, cut)}</span> : null}
        {inline(cut ? headline.slice(cut, cut + 1).toUpperCase() + headline.slice(cut + 1) : headline)}
      </span>
    </RefTab.Provider>
  ) : null;
  const ageText = age(card.at, now) || card.atLocal;
  const question = reviewPrompt?.question || request;
  const label = `${card.label ?? "No ticket"}, ${heading && !question ? lead : plain(question || lead)}`;

  return (
    <RefTime at={card.at}>
    <article
      ref={root}
      tabIndex={-1}
      className={`nc k-${tone}${stale ? " nc-stale" : ""}`}
      data-brief={brief ? "" : undefined}
      data-review={reviewPrompt ? "" : undefined}
      data-card={stale ? undefined : card.id}
      data-stale={stale ? "" : undefined}
      data-kind={card.kind}
      data-asked={card.asked?.length ? (card.asked.every((a) => a.answer) ? "answered" : "waiting") : undefined}
      data-verdict={verdict ? "" : undefined}
      data-lift={lift ? "" : undefined}
      data-inspected={isInspected(inspected, target, decisionSeq(card.token)) ? "true" : undefined}
      aria-label={label}
    >
      {verdict ? (
        <p className="dc-top nc-open" onClick={openDetails}>
          <VerdictMark verdict={verdict} />
          <span className="dc-wait num" title={card.atLocal || undefined}>{longest ? <b>Longest wait </b> : null}{ageText}</span>
        </p>
      ) : null}
      <p className="nc-top nc-open" onClick={openDetails}>
        {reviewPrompt ? <span className="nc-title">{reviewPrompt.question}</span> : brief ? subject : null}
        {card.exception ? null : parent && tkey ? (
          <span className="nc-key nc-issue" title={decision.parentIssue ?? undefined}>
            Issue <span className="nc-repo">{tkey.repo}</span><span className="nc-num num">{tkey.num}</span>
          </span>
        ) : tkey ? (
          <span className="nc-key" hidden={!!repeats}>
            <span className="nc-num num">{tkey.num}</span>
            {tkey.repo ? <span className="nc-repo">{tkey.repo}</span> : null}
          </span>
        ) : (
          <span className="nc-repo nc-nokey">{card.label ?? "No ticket"}</span>
        )}
        {kind && !verdict ? (
          <span className="nc-tags">
            <span className={`nc-kind is-${tone}`}>
              {tone === "fail" ? <Icon name="blocker" small /> : null}
              {kind}
            </span>
          </span>
        ) : null}
        {card.asked?.length ? (
          <span className="nc-asktag">
            <Icon name="discuss" small />
            {card.asked.every((a) => a.answer) ? "Answered" : "Asked"}
          </span>
        ) : null}
      </p>
      <p className="nc-line nc-open" data-fit-keep="" data-sure={decision.sure ? undefined : "false"} onClick={openDetails}>
        <span className="nc-target-in">
          <span className="nc-target" data-sure={decision.sure ? undefined : "false"} title={card.exception ? decision.target ?? undefined : undefined}>
            {request ? (
              <RefTab.Provider value={-1}>
                <span className="nc-request" title={plain(card.text)}><RefText text={request} /></span>
              </RefTab.Provider>
            ) : null}
            {decision.sure ? null : <Icon name="warning" small />}
            <span className="nc-target-text">
              {request && decision.sure ? null : brief && decision.pre === "Your call on " ? <span className="sr">{decision.pre}</span> : decision.pre}
              {decision.target && decision.change && decision.url ? (
                <a className="nc-pr" href={decision.url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${decision.target}`} onClick={(e) => e.stopPropagation()}>
                  {decision.target}
                </a>
              ) : source?.issue ? (
                <a className="nc-pr nc-source" href={source.href} target="_blank" rel="noopener noreferrer" aria-label={`Open ${source.label}`} onClick={(e) => e.stopPropagation()}>
                  {source.label}<Icon name="open" small />
                </a>
              ) : decision.target && decision.change ? (
                <span className="nc-pr">{decision.target}</span>
              ) : (
                decision.target && previewTarget(card, decision.target)
              )}
              {request && decision.sure ? null : decision.post}
            </span>
            {decision.sure ? null : <> <span className="nc-target-see">See Full message.</span></>}
            {decision.step ? <> <span className="nc-step num">{decision.step}</span></> : null}
            {source && !source.issue ? (
              <span className="nc-site" onClick={(e) => e.stopPropagation()}>
                <ThreadLink className="nc-pr nc-source" href={source.href} label={`Open ${source.label} for ${name}`}>
                  {source.label}<Icon name="open" small />
                </ThreadLink>
              </span>
            ) : null}
          </span>
          {proof && !card.exception ? (
            <RefTab.Provider value={-1}>
              <span className="nc-q nc-open" data-head={head ? "" : undefined} data-input={primary ? "" : undefined} title={note ? plain(card.text) : undefined}>
                {reviewPrompt ? inline(note) : note ? <RefText text={note} /> : null}
              </span>
            </RefTab.Provider>
          ) : null}
          {verdict && facts ? <Checks checks={facts.checks} /> : null}
        </span>
      </p>
      {waiting && send ? (
        <div
          className="nc-sending"
          data-fit-keep=""
          data-phase={send.phase}
          data-fate={glance ? undefined : fateOf(card, send.text, send.kind)}
          style={actHeight.current ? { minHeight: actHeight.current } : undefined}
          onFocus={() => (owns.current = true)}
          onBlur={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) owns.current = false;
          }}
        >
          {glance ? null : <FateGlyph fate={fateOf(card, send.text, send.kind)} />}
          <button type="button" className="nc-what" aria-expanded={whole} data-open={whole ? "true" : undefined} onClick={() => setWhole((v) => !v)}>
            {sent ? `${what}. ${card.loosePr ? "Waiting for the board." : "Waiting for the ticket."}` : what}
          </button>
          {send.phase === "waiting" ? (
            <button
              ref={undoBtn}
              type="button"
              className="nc-btn nc-undo"
              aria-label={`Undo ${undoName}`}
              onClick={undo}
            >
              Undo
            </button>
          ) : null}
          <UndoCountdown until={send.until} ms={send.ms} counting={send.phase === "waiting"} />
        </div>
      ) : (
        <div className="nc-act" data-compare={reviewPrompt ? "" : undefined} data-fit-keep="" ref={actBox}>
          {card.exception ? (
            <span className="nc-opts">
              <ReviewException request={card.exception} disabled={stale} onReview={(from) => openFull(card, from)} />
            </span>
          ) : options.length || primary || showDismiss ? (
            <span className="nc-opts">
              {options.map((o, i) =>
                opensThread(card, o) && link ? (
                  <ThreadLink key={o} href={link} label={`${optText(o, card.options)}, ${name}`} className={answerClass(i)} opt={optNo(card, o)} detail={detail.handlers(o)}>
                    <span className="nc-opt-text">{optText(o, card.options)}</span>
                  </ThreadLink>
                ) : (
                <button
                  key={o}
                  type="button"
                  data-opt={optNo(card, o)}
                  data-answer={o}
                  data-meaning={pair ? "" : undefined}
                  data-case={fates[i] === "main" ? (verdict?.ready && !blocked ? "ready" : "open") : undefined}
                  aria-description={pair?.meanings[i]}
                  className={answerClass(i)}
                  aria-label={`${optionLabel(o)}, reply to ${name}`}
                  aria-disabled={blocked ? "true" : undefined}
                  {...detail.handlers(o)}
                  onClick={(e) => {
                    if (blocked || !detail.click(e, o)) start("answer", o);
                  }}
                >
                  {pair && forked && fates[i] ? <FateGlyph fate={fates[i]} /> : null}
                  <span className="nc-opt-text">{optionLabel(o)}</span>
                  {pair ? <span className="nc-meaning">{pair.labels[i]}</span> : null}
                </button>
                ),
              )}
              {options.length > 1 ? (
                <button
                  type="button"
                  className="nc-btn nc-quiet nc-plus"
                  hidden={!over.length}
                  aria-label={`${Math.max(1, over.length)} more ${over.length > 1 ? "answers" : "answer"} for ${name}`}
                  aria-haspopup="menu"
                  aria-expanded={chipOpen}
                  onClick={(e) => openOver(e.currentTarget)}
                >
                  +{Math.max(1, over.length)}
                </button>
              ) : null}
              {primary ? (
                <button type="button" className="nc-btn nc-answer" aria-label={`${replyWith} to ${name}`} aria-expanded={box === "reply"} onClick={openReply}>
                  <span className="nc-opt-text">{brief ? "Reply" : replyWith}</span>
                </button>
              ) : null}
              {showDismiss ? (
                <button
                  type="button"
                  className="nc-btn nc-dismiss"
                  aria-label={`Dismiss ${name}`}
                  aria-disabled={blocked ? "true" : undefined}
                  onClick={() => {
                    if (!blocked) start("dismiss", "");
                  }}
                >
                  Dismiss
                </button>
              ) : null}
            </span>
          ) : null}
          <span className="nc-tail">
            {card.run?.epic ? (
              <button
                type="button"
                className={`nc-btn nc-quiet${runOver ? " nc-over" : ""}`}
                data-part="runbtn"
                aria-label={runAria(card.run, card.label)}
                aria-disabled={blocked ? "true" : undefined}
                onClick={(e) => {
                  if (!blocked && card.run) openRun(runTarget(card.run), e.currentTarget, runOpts(card));
                }}
              >
                Preview run…
              </button>
            ) : null}
            <span className="nc-age num" title={card.atLocal || undefined}>
              {ageText}
            </span>
            <MoreMenu
              name={name}
              items={items}
              opener={openMore}
              onDigit={(d) => {
                const o = over.find((x) => String(optNo(card, x)) === d);
                return o === undefined ? undefined : `opt:${o}`;
              }}
              onOpen={(o) => {
                onMenu(o);
                if (!o) setChipOpen(false);
              }}
            />
          </span>
          {detail.layer}
        </div>
      )}
      {earlier ? (
        <p className="nc-earlier">
          <span className="nc-earlier-text">Your earlier draft: {quote(earlier.text)}</span>
          {draft ? (
            <button type="button" className="nc-btn nc-quiet" aria-disabled={stale || undefined} aria-label={`Copy your earlier draft for ${name}`} onClick={() => !stale && copyDraft(earlier.text, announce)}>
              Copy
            </button>
          ) : (
            <button type="button" className="nc-btn nc-quiet" aria-disabled={stale || undefined} aria-label={`Use your earlier draft for ${name}`} onClick={useEarlier}>
              Use your earlier draft
            </button>
          )}
          <button type="button" className="nc-btn nc-quiet" aria-disabled={stale || undefined} aria-label={`Discard your earlier draft for ${name}`} onClick={dropEarlier}>
            Discard
          </button>
        </p>
      ) : null}
      {replying && (!waiting || dictating) && !parked ? (
        <form className="nc-reply" data-mode={box} onSubmit={submit}>
          <input
            ref={input}
            type="text"
            autoComplete="off"
            aria-label={asking ? `Ask about ${name}` : `Reply to ${name}`}
            placeholder={asking ? "Ask about this card" : "Reply in your own words"}
            value={draft}
            onChange={(e) => {
              setDraft(e.target.value);
              dict?.typed(slot);
            }}
            onKeyDown={escape}
          />
          {dict ? <MicButton slot={slot} label={asking ? `Dictate a question about ${name}` : `Dictate a reply to ${name}`} /> : null}
          <button type="submit" className="nc-btn" aria-label={asking ? `Send question about ${name}` : `Send reply to ${name}`} aria-disabled={blocked ? "true" : undefined}>
            {asking ? "Ask" : "Send"}
          </button>
          {dict ? <DictBox slot={slot} onFocusField={() => input.current?.focus()} /> : null}
        </form>
      ) : null}
      {snoozing && !stale ? (
        <form
          className="nc-snooze"
          aria-label={`Snooze ${name}`}
          onSubmit={submitSnooze}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.preventDefault();
            e.stopPropagation();
            closeSnooze();
          }}
        >
          <label className="nc-snooze-field">
            <span>Wake at</span>
            <input ref={snoozeAt} type="datetime-local" required defaultValue={localInput(tomorrowAt(Date.now()))} aria-invalid={snoozeErr ? "true" : undefined} />
          </label>
          <label className="nc-snooze-field nc-snooze-why">
            <span>Ready when (optional)</span>
            <input ref={snoozeWhy} type="text" autoComplete="off" placeholder="What it waits for" />
          </label>
          <span className="nc-snooze-btns">
            <button type="submit" className="nc-btn" aria-label={`Snooze ${name} until that time`} aria-disabled={blocked || snoozeSending ? "true" : undefined}>
              Snooze
            </button>
            <button type="button" className="nc-btn nc-quiet" aria-label={`Cancel snoozing ${name}`} aria-disabled={snoozeSending ? "true" : undefined} onClick={closeSnooze}>
              Cancel
            </button>
          </span>
          {snoozeErr ? (
            <p className="nc-err" role="alert">
              {snoozeErr}
            </p>
          ) : null}
        </form>
      ) : null}
      {failed && !parked ? (
        <p className="nc-err" role="alert">
          {failed.error}
        </p>
      ) : null}
      {!brief ? subject : null}
      <div className="nc-body">
        {!proof ? <RefTab.Provider value={-1}>
          <p className="nc-q nc-open" data-esc={card.escalation ? "" : undefined} data-loose={card.loosePr ? "" : undefined} title={evidence && !parked ? plain(card.text) : undefined} onClick={openDetails}>
            {parked && failed ? (
              <>
                {replying ? (
                  <button type="button" className="nc-btn nc-quiet nc-edit" aria-label={`Edit your ${failed.kind === "discuss" ? "question about" : "reply to"} ${name}`} onClick={() => openBox(failed.kind === "discuss" ? "discuss" : "reply")}>
                    {failed.kind === "discuss" ? "Edit question" : "Edit reply"}
                  </button>
                ) : null}
                <span className="nc-err" role="alert">
                  {failed.error}
                </span>
              </>
            ) : note ? (
              <RefText text={note} />
            ) : null}
          </p>
        </RefTab.Provider> : null}
        {card.escalation ? (
          <p className="nc-esc nc-open" onClick={openDetails}>
            {escalationFacts(card.escalation, now).join(" · ")}
          </p>
        ) : null}
        {group ? <CauseLine group={group} /> : null}
        <span className="nc-quick" data-short={shortTools ? "" : undefined}>
          {behind && brief && !card.exception ? <BehindLine behind={behind} broken={isFail(card)} /> : null}
          {!card.exception ? (
            <IconButton icon="message" label={phoneTools ? "Read" : "Full message"} name={phoneTools ? "Read full message" : "Open full message"} className={`nc-btn nc-quiet nc-full${stale ? " nc-void" : ""}`} disabled={stale} aria-hidden={stale || undefined} aria-haspopup="dialog" onClick={(e) => openFull(card, e.currentTarget)} />
          ) : null}
          {link ? (
            <IconTip<HTMLAnchorElement> icon="open" label={shortTools ? "Thread" : threadText} name={threadName} tip={threadText} className="nc-btn nc-quiet nc-thr" render={({ "aria-label": aria, ...t }) => <ThreadLink {...t} href={link} label={aria} />} />
          ) : threadHref ? (
            <IconButton icon="open" label={threadText} name={threadName} className="nc-btn nc-quiet nc-thr nc-void" disabled aria-hidden />
          ) : null}
          {replyable(card) && !(primary && brief) ? (
            <IconButton
              icon={glance ? "reply" : "replyArrow"}
              label={shortTools ? "Reply" : "Reply in your own words"}
              name={`Reply in your own words to ${name}`}
              className={`nc-btn nc-quiet nc-rep${stale || waiting ? " nc-void" : ""}`}
              disabled={stale || waiting}
              aria-hidden={stale || waiting || undefined}
              onClick={openReply}
            />
          ) : null}
          {canDiscuss ? (
            <IconButton
              icon="discuss"
              label={shortTools ? "Ask first" : "Discuss this card"}
              name={shortTools ? `Ask first about ${name}. Keeps this card open.` : `Discuss ${name}`}
              className={`nc-btn nc-quiet nc-dis${stale || waiting ? " nc-void" : ""}`}
              disabled={stale || waiting}
              aria-hidden={stale || waiting || undefined}
              aria-expanded={asking}
              onClick={openDiscuss}
            />
          ) : null}
          {bottleneck ? (
            <BottleneckBadge
              who={card.label || card.id}
              text={bottleneck.text}
              issue={bottleneck.target.kind === "issue" ? shortRef(bottleneck.target.key) : null}
              onInspect={bottleneck.target.kind === "issue" && !stale ? (from) => inspect(bottleneck.target, from) : null}
            />
          ) : null}
        </span>
      </div>
      {clarify && !stale && !waiting ? (
        <div className="nc-clarify" role="group" aria-label={`Check your reply to ${who}`}>
          <p className="nc-clarify-text">{clarify.prompt}</p>
          {clarify.suggest && options.includes(clarify.suggest) ? <p className="nc-clarify-text">{`It may mean ${quote(optText(clarify.suggest, card.options))}: press that button on the card to choose it.`}</p> : null}
          <div className="nc-clarify-acts">
            <button type="button" className="nc-btn nc-answer" onClick={() => start("answer", clarify.text, clarify.check)}>
              {card.openIssue ? "Launch with my reply" : "Send as my answer"}
            </button>
            {clarify.discuss && canDiscuss ? (
              <button type="button" className="nc-btn nc-quiet" onClick={() => start("discuss", clarify.text, clarify.check)}>
                Ask as a question
              </button>
            ) : null}
          </div>
        </div>
      ) : null}
      <AskedThread fold={foldKey(card.token)} asked={card.asked ?? []} now={now} who={who} />
    </article>
    </RefTime>
  );
}

const LONG_ANSWER = 280;

function heldAsks(kept: CardAsk[], now: CardAsk[], mine: ReadonlySet<string>): CardAsk[] {
  const ids = new Set(kept.map((a) => a.id));
  const own = now.filter((a) => !ids.has(a.id) && mine.has(a.id));
  return [...kept, ...own.map((a) => (a.answer ? { ...a, answer: null } : a))];
}

const discussable = (card: PlacedCard) => !!card.ticket && !card.flow && !card.moveOffer;

function AskedAnswer({ text, whole, onWhole }: { text: string; whole: boolean; onWhole: () => void }) {
  const long = text.length > LONG_ANSWER || text.split("\n").length > 4;
  return (
    <>
      <p className="nc-ask-text" data-whole={whole || !long ? "" : undefined}>
        <RefText text={text} />
      </p>
      {long ? (
        <button type="button" className="nc-btn nc-quiet nc-ask-more" aria-expanded={whole} onClick={onWhole}>
          {whole ? "Show less" : "Show the whole answer"}
        </button>
      ) : null}
    </>
  );
}

function AskedThread({ fold: key, asked, now, who }: { fold: string; asked: CardAsk[]; now: number; who: string }) {
  const fold = useAskFold(key, asked);
  const list = useId();
  if (!asked.length) return null;
  const last = asked.reduce((m, a) => (Date.parse(a.at) > Date.parse(m.at) ? a : m), asked[0]!);
  const ago = age(last.at, now) || last.atLocal;
  const n = asked.length;
  return (
    <section className="nc-asked" aria-label="Your questions on this card">
      <button type="button" className="nc-asked-sum" aria-expanded={fold.open} aria-controls={fold.open ? list : undefined} onClick={fold.toggle}>
        <Icon name="chevron" small />
        <span className="nc-asked-text">
          {`${n} ${n === 1 ? "question" : "questions"} asked · ${n === 1 ? "" : "last "}`}
          <time className="nc-ask-at num" dateTime={last.at} title={last.atLocal || undefined}>
            {ago}
          </time>
        </span>
      </button>
      {fold.open ? (
        <ol id={list}>
          {asked.map((a) => (
            <AskedPair key={a.id} ask={a} now={now} who={who} open={fold.pairOpen(a.id)} onToggle={() => fold.togglePair(a.id)} whole={fold.wholeOpen(a.id)} onWhole={() => fold.toggleWhole(a.id)} />
          ))}
        </ol>
      ) : null}
    </section>
  );
}

function AskedPair({ ask: a, now, who, open, onToggle, whole, onWhole }: { ask: CardAsk; now: number; who: string; open: boolean; onToggle: () => void; whole: boolean; onWhole: () => void }) {
  const body = useId();
  return (
    <li className="nc-ask" data-open={open ? "" : undefined}>
      <button type="button" className="nc-ask-head" aria-expanded={open} aria-controls={open ? body : undefined} onClick={onToggle}>
        <span className="nc-ask-line">
          <Icon name="chevron" small />
          <span className="nc-ask-who">You asked</span>
          <time className="nc-ask-at num" dateTime={a.at} title={a.atLocal || undefined}>
            {age(a.at, now) || a.atLocal}
          </time>
          {open ? null : <span className="nc-ask-state">{a.answer ? "answered" : "waiting"}</span>}
        </span>
        <span className="nc-ask-text nc-ask-q" data-whole={open ? "" : undefined}>
          {plain(a.text)}
        </span>
      </button>
      {!open ? null : a.answer ? (
        <div className="nc-ans" id={body}>
          <p className="nc-ask-line">
            <span className="nc-ask-who">{a.answer.by} answered</span>
            <time className="nc-ask-at num" dateTime={a.answer.at} title={a.answer.atLocal || undefined}>
              {age(a.answer.at, now) || a.answer.atLocal}
            </time>
          </p>
          <RefTime at={a.answer.at}>
            <AskedAnswer text={a.answer.text} whole={whole} onWhole={onWhole} />
          </RefTime>
        </div>
      ) : (
        <p className="nc-ask-wait" id={body}>
          Waiting for {who} to answer
        </p>
      )}
    </li>
  );
}

type Box = { x: number; y: number };

const itemsOf = (root: Element | null | undefined) => [...(root?.querySelectorAll<HTMLElement>(":scope > .nc-item") ?? [])];

function boxesOf(ul: HTMLElement | null): Map<string, Box> {
  const out = new Map<string, Box>();
  if (!ul) return out;
  for (const li of itemsOf(ul)) {
    const r = li.getBoundingClientRect();
    if (li.dataset.key) out.set(li.dataset.key, { x: r.left, y: r.top });
  }
  return out;
}

function topRow(ul: HTMLElement | null): HTMLElement[] {
  const items = itemsOf(ul).filter((li) => li.dataset.key);
  const first = items[0]?.offsetTop;
  return items.filter((li) => li.offsetTop === first);
}

const PEEK = 48;
const NUDGE = 8;

function lineFor(ul: HTMLElement | null, line: HTMLElement | null, debt: number): number {
  const body = ul?.closest<HTMLElement>(".pane-body");
  if (!ul || !body) return 0;
  const top = (line ?? ul).getBoundingClientRect().top;
  const b = body.getBoundingClientRect();
  if (top < b.top - 1) return 0;
  return Math.max(0, Math.min(Math.max(dockOver(ul, top), debt), roomBelow(ul, top, b)));
}

function dockOver(el: HTMLElement, top: number): number {
  const dock = document.querySelector<HTMLElement>(".done-dock");
  const d = dock?.getBoundingClientRect();
  const u = el.getBoundingClientRect();
  return dock && d && d.left < u.right && u.left < d.right ? Math.ceil(d.top + dock.scrollHeight - top) : 0;
}

function roomBelow(el: HTMLElement, top: number, body: DOMRect): number {
  const gap = parseFloat(getComputedStyle(el.parentElement ?? el).rowGap) || 0;
  return Math.floor(body.bottom - top - gap - PEEK);
}

function copyDraft(text: string, announce: Announce) {
  if (!navigator.clipboard) return announce("Could not copy your draft.");
  void navigator.clipboard.writeText(text).then(
    () => announce("Copied your draft."),
    () => announce("Could not copy your draft."),
  );
}

const calm = () => typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function KeptDraftLine({ draft, announce, onDrop }: { draft: KeptDraft; announce: Announce; onDrop: () => void }) {
  const store = useBoardStore();
  const about = draft.about || draft.id;
  const drop = () => {
    store.setDraft(draft.key, "");
    announce(`Discarded your draft for ${about}.`);
    onDrop();
  };
  return (
    <span className="nc-kept">
      <span className="nc-kept-text">
        Your draft for {about}: {quote(draft.text)}
      </span>
      <button type="button" className="nc-btn nc-quiet" aria-label={`Copy your draft for ${about}`} onClick={() => copyDraft(draft.text, announce)}>
        Copy
      </button>
      <button type="button" className="nc-btn nc-quiet" aria-label={`Discard your draft for ${about}`} onClick={drop}>
        Discard
      </button>
    </span>
  );
}

export function snoozedHeadFor(root: ParentNode, key: string): HTMLElement | null {
  const group = root.querySelector<HTMLElement>(".nc-snoozed");
  if (!group || !(JSON.parse(group.dataset.keys ?? "[]") as string[]).includes(key)) return null;
  return group.querySelector<HTMLElement>('.nc-snz-head[aria-expanded="false"]');
}

function SnoozedGroup({ cards, now, announce, onBack, held = false, inline = false }: { cards: readonly PlacedCard[]; now: number; announce: Announce; onBack: (key: string) => boolean; held?: boolean; inline?: boolean }) {
  const store = useBoardStore();
  const tree = useBoard((s) => s.board?.tree);
  const [open, setOpen] = useState(false);
  const [waking, setWaking] = useState<ReadonlySet<string>>(new Set());
  const [stuck, setStuck] = useState<ReadonlySet<string>>(new Set());
  const section = useRef<HTMLElement>(null);
  const stayIn = useRef<HTMLElement | null>(null);
  const head = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const id = useId();
  const keys = cards.map(cardKey);
  const sig = keys.join("\n");
  const listed = useRef<string[]>([]);
  const had = useRef<string | null>(null);
  const fresh = new Map(cards.map((c) => [cardKey(c), c]));
  const rows = useRef<readonly PlacedCard[]>(cards);
  const shown = held && open ? rows.current.map((c) => fresh.get(cardKey(c)) ?? c) : cards;
  rows.current = shown;
  stayIn.current = section.current?.closest<HTMLElement>(".nc-pane") ?? stayIn.current;
  const active = document.activeElement;
  had.current = active && section.current?.contains(active) ? (active.closest<HTMLElement>(".nc-snz")?.dataset.key ?? "") : null;
  useLayoutEffect(() => {
    const before = listed.current;
    listed.current = keys;
    setStuck((was) => ([...was].every((k) => keys.includes(k)) ? was : new Set([...was].filter((k) => keys.includes(k)))));
    const f = had.current;
    const now = document.activeElement;
    if (f === null || (now && now !== document.body && now.isConnected)) return;
    const gone = before.filter((k) => !keys.includes(k));
    const back = f && gone.includes(f) ? f : gone[0];
    if (back && onBack(back)) return;
    const stay = list.current?.querySelector<HTMLElement>(".nc-snz") ?? head.current;
    if (stay) return stay.focus({ preventScroll: true });
    stayIn.current?.querySelector<HTMLElement>("article.nc, .nc-gone, .all-clear, .nc-none")?.focus({ preventScroll: true });
  }, [sig]);
  useEffect(() => {
    if (!shown.length) setOpen(false);
  }, [shown.length]);
  if (!shown.length) return null;
  const wake = (card: PlacedCard) => {
    const key = cardKey(card);
    if (waking.has(key) || !fresh.has(key)) return;
    setWaking((was) => new Set(was).add(key));
    setStuck((was) => new Set([...was].filter((k) => k !== key)));
    const who = card.label ?? card.id;
    void store.wakeCard(card).then((r) => {
      setWaking((was) => new Set([...was].filter((k) => k !== key)));
      if (r === "woke") announce(`Woke ${who}. It is back in Needs you.`);
      else if (r === "awake") announce(`${who} was already awake. It comes back with the next board update.`);
      else if (listed.current.includes(key)) setStuck((was) => new Set(was).add(key));
    });
  };
  return (
    <section ref={section} className="nc-snoozed" aria-label="Snoozed cards" data-keys={JSON.stringify(keys)} data-inline={inline ? "" : undefined}>
      <button ref={head} type="button" className="nc-btn nc-quiet nc-snz-head" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen((o) => !o)}>
        <Icon name={open ? "collapse" : "expand"} small />
        {inline ? (
          <>
            <span className="num">{cards.length}</span> snoozed
          </>
        ) : (
          <>
            Snoozed <span className="num">({cards.length})</span>
          </>
        )}
      </button>
      {open ? (
        <ul ref={list} id={id} className="nc-snz-list" aria-label="Snoozed">
          {shown.map((card) => {
            const key = cardKey(card);
            const name = cardName(card);
            const awake = !fresh.has(key);
            const parsed = parseAsk(card, true);
            const t = tileText(card, parsed, tree ? ticketTitle(ticketOf(card, tree)) : "");
            const ask = (isMergeGate(card) ? parsed.ask : "") || (t.heading ? t.rest : t.lead === card.id ? "" : t.lead) || parsed.ask;
            const until = wakeAt(card);
            const target = targetOf(card);
            return (
              <li key={key} className="nc-snz" tabIndex={-1} data-card={card.id} data-key={key}>
                <span className="nc-snz-what">
                  <span className="nc-snz-key">{target}</span>
                  {t.heading ? <span className="nc-snz-title">{t.heading}</span> : null}
                </span>
                {ask ? <span className="nc-snz-ask">{plain(ask)}</span> : null}
                {card.readyWhen ? <span className="nc-snz-ready">Ready when: {card.readyWhen}</span> : null}
                {until !== null && !awake ? (
                  <span className="nc-snz-at num" title={new Date(until).toLocaleString()}>
                    Wakes {wakeText(until, Math.max(now, Date.now()))}
                  </span>
                ) : null}
                <button type="button" className="nc-btn nc-snz-wake" aria-label={awake ? `${name} is awake and back in Needs you` : `Wake ${name} now${target !== (card.label ?? card.id) ? `, for ${target}` : ""}`} aria-disabled={waking.has(key) || awake ? "true" : undefined} onClick={() => wake(card)}>
                  {awake ? "Awake" : "Wake now"}
                </button>
                {stuck.has(key) ? (
                  <p className="nc-err nc-snz-err" role="alert">
                    The board did not wake it. Try again.
                  </p>
                ) : null}
              </li>
            );
          })}
        </ul>
      ) : null}
    </section>
  );
}

interface GlanceSay {
  icon: IconName;
  text: string;
  clear: boolean;
}

export function glanceSay(t: Tally | null, o: { offline: boolean; stale: boolean; shown: number; hiddenAll: number; refused: number }): GlanceSay {
  if (!t) return { icon: "warning", text: "Loading the board", clear: false };
  const unsure = o.offline ? "Board offline" : o.stale ? "Board stale" : "";
  const parts = [unsure];
  if (o.shown || t.due) {
    parts.push(t.due + t.hidden ? `${t.due + t.hidden} due` : "Nothing due");
    if (t.pending) parts.push(plural(t.pending, "reply pending", "replies pending"));
    if (t.hidden) parts.push(`${t.hidden} hidden by the filter`);
  } else if (t.hidden) parts.push(`${t.hidden} due, hidden by the filter`);
  else if (unsure) parts[0] = `${unsure}: can't confirm what needs you`;
  else if (o.hiddenAll) parts.push(`Nothing due · ${plural(o.hiddenAll, "reply pending", "replies pending")}, hidden by the filter`);
  else if (o.refused) parts.push(`Nothing due · ${plural(o.refused, "reply", "replies")} not sent`);
  else parts.push("Nothing needs you now");
  const clear = !o.shown && !t.due && !unsure && !t.hidden && !o.hiddenAll && !o.refused;
  const icon: IconName = clear ? "clear" : unsure || t.hidden || o.hiddenAll ? "warning" : o.refused ? "blocker" : "gate";
  return { icon, text: parts.filter(Boolean).join(" · "), clear };
}

function GlanceLine({ tally, offline, stale, shown, hiddenAll, refused, free, snoozed, lead, fold }: { tally: Tally | null; offline: boolean; stale: boolean; shown: number; hiddenAll: number; refused: number; free: Record<string, string>; snoozed: ReactNode; lead: ReactNode; fold: ReactNode }) {
  const say = glanceSay(tally, { offline, stale, shown, hiddenAll, refused });
  const phone = useContext(GlanceContext) === "phone";
  return (
    <div className="nc-glance" data-simple={say.icon === "gate" && !tally?.pending ? "" : undefined} data-clear={say.clear ? "" : undefined}>
      <p className={shown ? "nc-glance-say" : say.clear ? "nc-glance-say all-clear" : "nc-glance-say nc-none"} role="status" tabIndex={shown ? undefined : -1} {...free}>
        <Icon name={say.icon} small />
        <span className="all-clear-text">{phone && shown ? "All requests · " : ""}{say.text}</span>
      </p>
      {fold}
      {lead}
      {snoozed}
    </div>
  );
}

type Landing = "scroll" | "still" | "target";

function swapDecision(from: HTMLElement) {
  const list = from.closest(".nc-list");
  if (!list || calm() || typeof from.animate !== "function") return;
  const rows = () => [...list.querySelectorAll<HTMLElement>(".nc-jump")];
  if (list.querySelector(".nc-jump-gone")) return;
  const before = rows().map((row) => row.dataset.jumpKey);
  const held = before.filter((key) => key !== from.dataset.jumpKey);
  const picked = before.indexOf(from.dataset.jumpKey);
  return (card: HTMLElement) => {
    if (calm() || !list.contains(card)) return;
    const next = rows();
    const returned = next.findIndex((row) => !before.includes(row.dataset.jumpKey));
    if (picked < 0 || returned < 0 || next.length !== before.length || list.querySelector(".nc-jump-gone")) return;
    if (next.filter((_, i) => i !== returned).some((row, i) => row.dataset.jumpKey !== held[i])) return;
    const timing = { duration: 250, easing: "cubic-bezier(.2, .72, .18, 1)" };
    const title = card.querySelector<HTMLElement>(".nc-top");
    title?.animate([{ transform: "translateY(5px)", opacity: .56 }, { transform: "none", opacity: 1 }], timing);
    const added = next[returned]!;
    const distance = added.offsetHeight * Math.sign(returned - picked);
    const moving = next.slice(Math.min(picked, returned), Math.max(picked, returned) + 1);
    if (distance && moving.some((row) => row.offsetHeight !== Math.abs(distance) || row.offsetLeft !== added.offsetLeft)) return;
    for (const row of moving) {
      if (row === added) {
        const cut = distance > 0 ? "100% 0 0" : "0 0 100%";
        row.animate([{ clipPath: `inset(${cut})` }, { clipPath: "inset(0)" }], timing);
      } else {
        row.animate([{ transform: `translateY(${distance}px)` }, { transform: "none" }], timing);
      }
    }
  };
}

function useCutOff(pane: { current: HTMLElement | null }, key: string | null): boolean {
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const el = pane.current;
    const body = el?.closest<HTMLElement>(".pane-body");
    const target = key && el ? itemsOf(el.querySelector(".nc-list")).find((x) => x.dataset.key === key)?.querySelector(".nc-target") : null;
    if (!body || !target || typeof IntersectionObserver === "undefined") {
      setCut(false);
      return;
    }
    let ratio = 1;
    const update = () => setCut(ratio < 1 && body.scrollTop === 0);
    const watch = new IntersectionObserver(([e]) => {
      ratio = e?.intersectionRatio ?? 1;
      update();
    }, { root: body, threshold: [0, 1] });
    watch.observe(target);
    body.addEventListener("scroll", update, { passive: true });
    return () => {
      watch.disconnect();
      body.removeEventListener("scroll", update);
      setCut(false);
    };
  }, [pane, key]);
  return cut;
}

interface SentAnswer {
  key: string;
  thread: string | null;
  url: string | null;
  fate: Sent["fate"];
  what: string;
}

function sentTarget(card: PlacedCard, url: string | null): string {
  const m = /([^/]+)\/(?:-\/)?(?:pull|merge_requests)\/(\d+)/.exec(url ?? "");
  return m ? `${m[1]}#${m[2]}` : (card.label ?? card.id);
}

function hasLanded(x: SentAnswer, board: BoardState): boolean {
  const kept = [...board.tree, ...(board.settled.tickets as BoardState["tree"])];
  if (x.fate === "main") {
    const id = x.url ? prIdentity(x.url) : null;
    if (!id) return false;
    const pr = treePr(x.url, kept);
    return (!!pr && prVerdict(pr) === "merged") || board.history.events.some((e) => e.kind === "merge" && !!e.pr && prIdentity(e.pr.url) === id);
  }
  return x.fate === "drop" && !ticketsOf(board.tree).some((t) => t.thread === x.thread && !t.done);
}

export function NeedsYou() {
  const board = useBoard((s) => s.board);
  const [answered, setAnswered] = useState<readonly SentAnswer[]>([]);
  const onSent = useCallback((card: PlacedCard, { kind, text, url }: Answered) => {
    if (kind === "discuss") return;
    const key = cardKey(card);
    const next = { key, thread: cardThread(card), url, fate: fateOf(card, text, kind), what: sentTarget(card, url) };
    setAnswered((was) => [...was.filter((x) => x.key !== key), next]);
  }, []);
  const landed = useRef(new Set<string>());
  const flights = useRef<Flights>(new Map()).current;
  const flow = useBoard((s) => s.flow.data);
  const flowError = useBoard((s) => s.flow.error);
  const sends = useBoard((s) => s.sends);
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const stale = useBoard(isStale);
  const attention = useAttention();
  const now = useNow(AGE_TICK_MS);
  const [said, setSaid] = useState("");
  const notices = useBoard((s) => s.notices);
  const store = useBoardStore();
  const glance = useContext(GlanceContext);
  const overview = useContext(GlanceOverviewSlot)?.target;
  const revealPane = useRevealPane();
  const tally = useNeedsTally();
  const phone = useContext(PhoneTabsContext) && !glance;
  const [pick, setPick] = useState<string | null>(null);
  const limit = glance === "phone" ? 0 : glance || phone ? 1 : TILE_LIMIT;

  const announce = useCallback<Announce>((text) => setSaid(text), []);
  const open = useOpenFull();
  const openFull = useCallback((card: PlacedCard, from: HTMLElement) => open(cardKey(card), from), [open]);

  const split = useSnoozeSplit();
  const cards = split.awake;
  const tree = board?.tree;
  const flowOn = board?.flow === true;
  const fx = useMemo(() => new FlowIndex(flowOn ? flow : null), [flow, flowOn]);
  const filter = useBoardFilter();
  const causes = board?.causes;
  const ranked = useMemo(() => (cards && tree ? sortCards(cards, fx, tree) : []), [cards, tree, fx]);
  const rank = useMemo(() => new Map(ranked.map((c, i) => [cardKey(c), i])), [ranked]);
  const all = useMemo(() => keepCausesTogether(ranked, causes), [ranked, causes]);
  const sorted = useMemo(() => all.filter(filter.card), [all, filter]);
  const snoozed = useMemo(() => split.snoozed.filter(filter.card), [split.snoozed, filter]);
  const snoozedIds = new Set(split.snoozed.map(cardKey));
  const dictSnap = useOptionalDictSnapshot();
  const seen = useRef(new Map<string, { card: PlacedCard; at: number }>());
  const holding = useMemo(() => new Set([dictSnap.session?.slot, ...Object.keys(dictSnap.notes)].filter((x): x is string => !!x?.startsWith(REPLY_SLOT)).map((x) => x.slice(REPLY_SLOT.length))), [dictSnap]);
  const shown = useMemo(() => {
    const keys = new Set(sorted.map(cardKey));
    const live = new Map(all.map((c) => [cardKey(c), c]));
    const out: { card: PlacedCard; stale: boolean }[] = sorted.map((card) => ({ card, stale: false }));
    for (const [k, v] of [...seen.current].sort((a, b) => a[1].at - b[1].at)) {
      if (keys.has(k)) continue;
      const now = live.get(k);
      if (holding.has(k)) out.splice(Math.min(v.at, out.length), 0, { card: now ?? v.card, stale: !now });
      else seen.current.delete(k);
    }
    out.forEach((x, at) => seen.current.set(cardKey(x.card), { card: x.card, at }));
    return out;
  }, [all, sorted, holding]);
  const asks = useMemo(() => new Map(shown.map(({ card: c }) => [cardKey(c), parseAsk(c, true)])), [shown]);
  const tileActs = useRef<ActsMap>(new Map()).current;
  const { inspect } = useInspector();
  const ticketGo = useContext(TicketGo);

  const build = (row: HTMLElement): MenuSpec | null => {
    const key = row.closest<HTMLElement>(".nc-item")?.dataset.key;
    const card = row.dataset.card && key ? shown.find((x) => !x.stale && cardKey(x.card) === key)?.card : undefined;
    if (!card || !key || !tree) return null;
    const who = card.label ?? card.id;
    const name = cardName(card);
    const send = sends.find((x) => x.id === card.id && x.inst === cardInstance(card)) ?? null;
    const waiting = send !== null && send.phase !== "failed";
    const acts = tileActs.get(key)?.current;
    const fullLabel = fullMessageLabel(card);
    const inspectItem = { id: "inspect", label: "Inspect", name: `Inspect card ${name}`, run: () => inspect({ kind: "card", key: card.id }, row) };
    if (waiting) return { label: `Actions for card ${name}`, items: [ctlItem(row, ".nc-undo", "Undo", "undo"), "sep", inspectItem] };
    const opts = [...row.querySelectorAll<HTMLElement>(".nc-opts button[data-opt]")].map((b) => ctlItem(row, `.nc-opts button[data-opt="${b.dataset.opt}"]`, undefined, `opt:${b.dataset.opt}`));
    const t = ticketOf(card, tree);
    const ask = asks.get(key);
    const review = ask?.link && safeUrl(ask.link.href) ? ask.link : null;
    const link = safeUrl(card.link);
    const thread = cardThread(card);
    return {
      label: `Actions for card ${name}`,
      items: [
        ...opts,
        replyable(card) && acts ? { id: "reply", label: "Reply…", name: `Reply in your own words to ${name}`, run: () => acts.reply() } : null,
        discussable(card) && acts ? { id: "discuss", label: "Discuss this card…", name: `Discuss ${name}`, run: () => acts.discuss() } : null,
        acts && dismissable(card) ? { id: "dismiss", label: "Dismiss", name: `Dismiss ${name}`, disabled: offline, run: () => acts.dismiss() } : null,
        "sep",
        inspectItem,
        thread && ticketGo && t && !t.done ? { id: "tickets", label: "Show in Tickets", name: `Show ${who} in Tickets, card ${card.id}`, run: () => ticketGo(thread, who, "issues") } : null,
        { id: "full", label: fullLabel, name: `${fullLabel} for ${name}`, run: () => openFull(card, row) },
        review ? { id: "review", label: review.text, name: `${review.text} for ${name}`, href: review.href } : null,
        link ? { id: "thread", label: "Open thread", name: `Open thread ${card.worker?.label ?? card.label ?? ""} for ${card.id}`, href: link, thread: true } : null,
      ],
    };
  };
  const [menuOn, menu, menuUp] = useRowMenu("article.nc", build);
  const [cardMenus, setCardMenus] = useState(0);
  const phoneList = usePaneMemory("phone:needs:whole", false);
  const localList = useState(false);
  const [whole, setWhole] = phone ? phoneList : localList;
  useLayoutEffect(() => {
    if (glance === "phone") setWhole(false);
  }, [glance, setWhole]);
  const listId = useId();
  const allBtn = useRef<HTMLButtonElement>(null);
  const fewer = useRef(false);
  const listedKeys = useRef(new Set<string>());
  const allOn = useRef(false);
  const onCardMenu = useCallback((open: boolean) => setCardMenus((n) => n + (open ? 1 : -1)), []);
  const busy = sends.some((s) => s.phase === "waiting" && !!cards?.some((c) => c.id === s.id && cardInstance(c) === s.inst)) || !!dictSnap.session?.slot?.startsWith(REPLY_SLOT) || menuUp || cardMenus > 0;
  const pane = useRef<HTMLDivElement>(null);
  const [frame, setFrame] = useState<HTMLElement | null>(null);
  const [folded, setFolded] = useState(false);
  const hold = usePaneHold<HTMLDivElement, HTMLUListElement>(busy, !folded);
  const workbench = useContext(WorkbenchContext);
  const prior = useRef<string[] | null>(null);
  const last = useRef(new Map<string, PlacedCard>());
  const reveal = useRef(new Set<string>());
  const sizes = useRef(new Map<string, number>());
  const seenKeys = useRef<Set<string> | null>(null);
  const arriving = useRef(new Map<string, number>());
  const sig = useRef(filter.sig);
  const land = useRef<"card" | number | { key: string; how?: Landing; swap?: (card: HTMLElement) => void } | null>(null);
  const talkShown = useRef(false);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const clear = useRef<{ text: string; h: number; keys: string } | null>(null);
  const owed = useRef(new Map<string, { h: number; text: string }>());
  const clearLine = useRef<HTMLDivElement>(null);
  const focused = useRef<{ key: string; at: number; el: Element } | null>(null);
  const wasHeld = useRef(false);
  const lead = useRef<string | null>(null);
  const asked = useRef(false);
  const firsts = useRef<Map<string, Box> | null>(null);
  const chips = useRef(new Map<string, Box>());
  const guard = useRef(new Map<string, number>());
  const shifted = useRef(0);
  const fullIds = useRef(new Set<number>());
  const bnKept = useRef<{ cardId: string; text: string; target: InspectTarget } | null>(null);
  const snoozedLast = useRef<ReadonlySet<string>>(new Set());
  const bareLast = useRef(false);
  const columnsAt = useRef(Infinity);
  const resting = useRef<{ x?: number; y?: number } | null>(null);
  const stepped = useRef(new Set<string>());
  const stepping = useRef("");
  if (sig.current !== filter.sig) {
    sig.current = filter.sig;
    prior.current = null;
    allOn.current = false;
    seenKeys.current = null;
  }
  const parting = !glance && !hold.held && !shown.length && !!prior.current?.length && !!workbench?.fits("needs");
  const held = hold.held || parting;
  useLayoutEffect(() => {
    if (!parting) return;
    return workbench?.releaseWithFit(() => {
      prior.current = null;
      bump();
    });
  }, [parting, workbench]);
  if ((wasHeld.current && !held) || asked.current) firsts.current = boxesOf(hold.list.el());
  const bn = useMemo(() => {
    const b = cards && tree ? bottleneckOf(cards, fx, tree) : null;
    const host = b ? cards?.find((c) => c.id === b.cardId) : undefined;
    if (!b || !host || !tree) return null;
    const target: InspectTarget = refKey(fx.nodeOf(host, tree)?.id) === refKey(b.issueId) ? { kind: "card", key: b.cardId } : { kind: "issue", key: b.issueId };
    return { cardId: b.cardId, text: b.text, target };
  }, [cards, tree, fx]);
  const fails = notices.filter((n) => n.tone === "fail");
  const at = Date.now();
  const arrivals: PlacedCard[] = [];
  let changes = 0;
  let talk = 0;
  const talkKeys: string[] = [];
  const slots: Slot[] = [];
  const here = new Set(board?.cards.map(cardKey));
  const gone = glance || !board ? [] : answered.filter((x) => !here.has(x.key));
  const trail = gone.map((x): Sent => {
    if (board && hasLanded(x, board)) landed.current.add(x.key);
    return { key: x.key, what: x.what, fate: x.fate, landed: landed.current.has(x.key) };
  });
  for (const x of trail) {
    if (flights.has(x.key)) continue;
    const from = itemsOf(hold.list.el()).find((li) => li.dataset.key === x.key && li.dataset.gone === undefined)?.querySelector(".nc-sending, .nc-act");
    if (from) {
      const at = from.getBoundingClientRect();
      if (at.width) flights.set(x.key, { x: at.left, y: at.top, scale: TAKEOFF });
    }
  }
  const mine = new Map(trail.map((x) => [x.key, x]));
  const goneText = (k: string, id: string, changed: boolean) => (mine.has(k) && !changed ? `${sentWord(mine.get(k)!)} ${mine.get(k)!.what}` : changed ? `${id} changed` : all.some((c) => cardKey(c) === k) ? `${id} hidden by the filter` : snoozedIds.has(k) ? `${id} snoozed` : `${id} resolved`);
  let fresh = false;
  if (!held || !prior.current || (bareLast.current && !prior.current.length)) {
    fresh = true;
    reveal.current.clear();
    bnKept.current = bn;
    fullIds.current = new Set(fails.map((n) => n.id));
    for (const x of shown) slots.push({ key: cardKey(x.card), ...x });
  } else {
    const cur = new Map(shown.map((x) => [cardKey(x.card), x]));
    const was = new Set(prior.current);
    const ids = new Set(prior.current.map((k) => last.current.get(k)?.id));
    const swaps = new Map<string, typeof shown>();
    const returning: typeof shown = [];
    for (const x of shown) {
      if (was.has(cardKey(x.card))) continue;
      if (ids.has(x.card.id)) swaps.set(x.card.id, [...(swaps.get(x.card.id) ?? []), x]);
      else if (!x.stale && snoozedLast.current.has(cardKey(x.card))) returning.push(x);
      else if (!x.stale) arrivals.push(x.card);
    }
    const lis = new Map(itemsOf(hold.list.el()).map((li) => [li.dataset.key, li]));
    for (const k of prior.current) {
      const x = cur.get(k);
      const old = x?.card ?? last.current.get(k);
      const swap = old ? (swaps.get(old.id) ?? []) : [];
      if (old) swaps.delete(old.id);
      if (x) {
        const kept = last.current.get(k);
        const held = kept && !talkShown.current ? heldAsks(kept.asked ?? [], x.card.asked ?? [], store.askedHere(k)) : null;
        const grew = !!held && JSON.stringify(held) !== JSON.stringify(x.card.asked ?? []);
        if (grew) {
          talk += 1;
          talkKeys.push(k);
        }
        slots.push({ key: k, ...x, card: grew ? { ...x.card, asked: held } : x.card });
        changes += swap.length;
        continue;
      }
      if (!old) continue;
      if (swap.length && reveal.current.has(k)) {
        for (const y of swap) slots.push({ key: cardKey(y.card), ...y });
        continue;
      }
      const li = lis.get(k);
      if (li && li.dataset.gone === undefined) sizes.current.set(k, li.getBoundingClientRect().height);
      slots.push({ key: k, gone: goneText(k, old.id, swap.length > 0), id: old.id, changed: swap.length > 0 });
      changes += swap.length;
    }
    for (const x of returning) slots.push({ key: cardKey(x.card), ...x });
    if (!glance && !phone && !whole) {
      for (const [i, x] of slots.entries()) {
        const row = columnsAt.current;
        if (!("gone" in x) || x.changed || i >= row || !mine.has(x.key) || store.draft(x.key)) continue;
        const li = lis.get(x.key);
        if (li && !stepped.current.has(x.key) && hovered(li)) {
          resting.current ??= {};
          continue;
        }
        const next = slots.findIndex((y, j) => j >= row && "card" in y && !y.stale);
        if (next < 0) break;
        firsts.current ??= boxesOf(hold.list.el());
        slots[i] = slots.splice(next, 1)[0]!;
        stepping.current = slots[i]!.key;
      }
    }
    for (const n of fullIds.current) if (!fails.some((f) => f.id === n)) fullIds.current.delete(n);
  }
  snoozedLast.current = snoozedIds;
  const opening = slots.filter((x) => "card" in x && baselineAsks(x.card.token, x.card.asked ?? [])).length > 0;
  if (opening && !firsts.current) firsts.current = boxesOf(hold.list.el());
  const keyed = new Set(slots.map((x) => x.key));
  const sentFor = (x: Slot) => ("card" in x ? sends.find((s) => s.id === x.card.id && s.inst === cardInstance(x.card)) : undefined);
  const pinned = (x: Slot) => "card" in x && (x.stale || holding.has(x.key) || store.draft(x.key) !== "" || !!sentFor(x));
  const wasListed = listedKeys.current;
  const rankOf = (x: Slot) => rank.get(x.key) ?? Infinity;
  const askable = slots.filter((x) => glance && "card" in x && !x.stale && (sentFor(x)?.phase ?? "failed") === "failed");
  const top = glance ? ((held ? askable.find((x) => x.key === lead.current) : undefined) ?? askable.reduce<Slot | undefined>((a, x) => (a && rankOf(a) <= rankOf(x) ? a : x), undefined) ?? slots[0]) : undefined;
  lead.current = top?.key ?? null;
  if (top && !held && slots[0] !== top) slots.unshift(...slots.splice(slots.indexOf(top), 1));
  const choosing = phone && slots.length > limit;
  const waits = (x: Slot | undefined) => !!x && "card" in x && !x.stale && (sentFor(x)?.phase ?? "failed") === "failed";
  const picked = slots.find((x) => x.key === pick);
  const selected = choosing ? (waits(picked) ? picked : slots.find(waits)) ?? picked ?? slots[0] : null;
  const compact = slots.length > limit ? slots.filter((x, i) => {
    if (pinned(x) || ("gone" in x && wasListed.has(x.key))) return true;
    if (glance === "phone") return false;
    if (selected) return x === selected;
    return top ? x === top || x.key === focused.current?.key : i < limit;
  }) : slots;
  const listed = whole ? slots : compact;
  const hidden = slots.filter((x) => !listed.includes(x)).flatMap((x) => ("card" in x ? [x.key] : x.changed ? shown.filter((y) => y.card.id === x.id && !keyed.has(cardKey(y.card))).map((y) => cardKey(y.card)) : []));
  const canFold = compact.length < slots.length || (glance && whole && slots.some((x) => "card" in x && (glance === "phone" || x !== top) && !pinned(x)));
  allOn.current = canFold || (held && allOn.current);
  const allLeaves = !allOn.current && !!allBtn.current && allBtn.current === document.activeElement;
  listedKeys.current = new Set(listed.map((x) => x.key));
  const unlistedKey = (k: string) => hidden.includes(k);
  for (const k of sizes.current.keys()) if (!keyed.has(k)) sizes.current.delete(k);
  const lineWas = clear.current;
  const keys = slots.map((x) => x.key).join("\n");
  if ((fresh || !slots.length) && keys !== clear.current?.keys) {
    const ul = hold.list.el();
    const sending = (k: string) => sends.some((s) => s.key === k && s.phase === "sending");
    const said = (k: string) => {
      const old = last.current.get(k);
      return old ? goneText(k, old.id, slots.some((x) => "card" in x && x.card.id === old.id)) : "";
    };
    for (const k of owed.current.keys()) if (!sending(k)) owed.current.delete(k);
    const left = topRow(ul).flatMap((li) => (keyed.has(li.dataset.key!) ? [] : [li]));
    for (const li of left) if (sending(li.dataset.key!)) owed.current.set(li.dataset.key!, { h: Math.ceil(li.getBoundingClientRect().height), text: said(li.dataset.key!) });
    const debt = Math.max(0, ...[...owed.current.values()].map((o) => o.h));
    const text = (left[0] && said(left[0].dataset.key!)) || clear.current?.text || [...owed.current.values()].find((o) => o.text)?.text;
    const at = ul ?? pane.current?.querySelector<HTMLElement>(".cm-needs, .all-clear, .nc-none") ?? null;
    const h = slots.length && text ? lineFor(at, clearLine.current, debt) : 0;
    clear.current = text && (h || !slots.length) ? { text, h, keys } : null;
  }
  const lineMade = !!clear.current && clear.current !== lineWas;
  const lineAt = clear.current ? `${clear.current.keys}\n${clear.current.h}` : "";
  const settle = (el: HTMLElement | null | undefined) => (lineMade && startsInView(el) ? { preventScroll: true } : undefined);
  prior.current = slots.map((x) => x.key);
  for (const x of slots) if ("card" in x) last.current.set(x.key, x.card);
  const known = seenKeys.current;
  for (const x of slots) if ("card" in x && known && !known.has(x.key)) arriving.current.set(x.key, at + flashMs());
  if (board && tree) seenKeys.current = new Set([...(known ?? []), ...slots.map((x) => x.key)]);
  const wake = Math.min(...arriving.current.values());
  useDeadline(wake, (now) => {
    for (const [k, until] of arriving.current) if (until <= now) arriving.current.delete(k);
    bump();
  });
  const bnShown = held ? bnKept.current : bn;
  const full = fails.filter((n) => fullIds.current.has(n.id));
  const counted = fails.filter((n) => !fullIds.current.has(n.id));
  const urgent = arrivals.filter(isFail).length;
  const heldWord = arrivals.length ? `${arrivals.length} new${urgent ? ` - ${plural(urgent, "blocker", "blockers")}` : ""}` : "";
  talkShown.current = false;
  const talkWord = talk ? plural(talk, "update", "updates") : "";
  const heldSay = [arrivals.length ? `${plural(arrivals.length, "new card", "new cards")}${urgent ? `, ${plural(urgent, "blocker", "blockers")}` : ""}` : "", talk ? plural(talk, "card update", "card updates") : ""].filter(Boolean).join(", ");
  const order = slots.flatMap((x) => ("card" in x ? [x.key] : []));
  const placed = new Set(order);
  const reorder =
    held &&
    (changes > 0 ||
      slots.some((x) => "gone" in x) ||
      order.join("\n") !==
        shown
          .map((x) => cardKey(x.card))
          .filter((k) => placed.has(k))
          .join("\n"));
  useEffect(() => {
    if (heldSay) announce(heldSay);
  }, [heldSay, announce]);
  const backTo = (key: string, how: Landing = "scroll", from?: HTMLElement) => {
    if (!slots.some((x) => "card" in x && x.key === key)) return false;
    if (glance === "phone") revealPane("needs");
    const swap = from ? swapDecision(from) : undefined;
    land.current = swap ? { key, how, swap } : { key, how };
    bump();
    return true;
  };
  const request = (to: "card" | number) => {
    prior.current = null;
    asked.current = true;
    land.current = to;
    bump();
  };
  const showHeld = () => {
    const next = shown.map((x) => cardKey(x.card));
    if (arrivals.some((c) => next.indexOf(cardKey(c)) >= limit)) setWhole(true);
    setPick(null);
    hold.list.toTop();
    request("card");
  };
  const showTalk = () => {
    if (talkKeys.some(unlistedKey)) setWhole(true);
    talkShown.current = true;
    asked.current = true;
    if (talkKeys[0]) land.current = { key: talkKeys[0] };
    bump();
  };
  const showNotices = () => {
    const first = counted[0];
    if (first) request(first.id);
  };
  const showNews = useRef<() => void>(() => {});
  showNews.current = heldWord ? showHeld : talkWord ? showTalk : showNotices;
  const refusedWord = counted.length ? `${plural(counted.length, "reply", "replies")} not sent` : "";
  const newsLabel = [heldWord && `${heldWord} waiting`, talkWord && `${talkWord} waiting`, refusedWord].filter(Boolean).join(", ");
  const newsUrgent = urgent > 0 || counted.length > 0;
  useEffect(() => {
    if (!newsLabel) return;
    setPaneNews("needs", { label: newsLabel, urgent: newsUrgent, show: () => showNews.current() });
    return () => setPaneNews("needs", null);
  }, [newsLabel, newsUrgent]);
  const toggleAll = () => {
    if (whole && glance) allBtn.current?.focus({ preventScroll: true });
    const next = whole ? undefined : slots.find((x) => "card" in x && unlistedKey(x.key));
    if (next) land.current = { key: next.key };
    fewer.current = whole;
    setPick(null);
    setWhole(!whole);
  };
  useLayoutEffect(() => {
    const f = pane.current?.parentElement?.closest<HTMLElement>(".pane") ?? null;
    if (f !== frame) setFrame(f);
  });
  const holdBody = useRef(hold.body);
  holdBody.current = hold.body;
  const holdFrame = hold.frame;
  useEffect(() => {
    holdFrame(frame);
    if (!frame) return;
    const shut = () => frame.hasAttribute("data-folded");
    const relay = (name: "onPointerEnter" | "onPointerLeave" | "onPointerOver") => (e: globalThis.PointerEvent | Event) => {
      if (name === "onPointerEnter" && shut()) return;
      const { pointerType, target, currentTarget, relatedTarget } = e as globalThis.PointerEvent;
      holdBody.current[name]({ nativeEvent: e, pointerType, target, currentTarget, relatedTarget } as unknown as PointerEvent<HTMLDivElement>);
    };
    const handlers = [
      ["pointerenter", relay("onPointerEnter")],
      ["pointerleave", relay("onPointerLeave")],
      ["pointerover", relay("onPointerOver")],
    ] as const;
    for (const [type, fn] of handlers) frame.addEventListener(type, fn);
    const look = () => {
      setFolded(shut());
      if (shut()) relay("onPointerLeave")(new Event("pointerleave"));
      else if (hovered(frame)) relay("onPointerEnter")(new Event("pointerenter"));
    };
    look();
    const watch = new MutationObserver(look);
    watch.observe(frame, { attributes: true, attributeFilter: ["data-folded"] });
    return () => {
      watch.disconnect();
      setFolded(false);
      for (const [type, fn] of handlers) frame.removeEventListener(type, fn);
    };
  }, [frame, holdFrame]);
  const inFrame = <E extends HTMLElement>(leave: (e: PointerEvent<E>) => void) => (e: PointerEvent<E>) => {
    if (frame && e.relatedTarget instanceof Node && frame.contains(e.relatedTarget)) return;
    leave(e);
  };
  const onStatus = useRef(false);
  onStatus.current = !!document.activeElement?.matches(".all-clear, .nc-none") && !!pane.current?.contains(document.activeElement);
  useLayoutEffect(() => {
    const a = document.activeElement;
    if (!onStatus.current || (a && a !== document.body)) return;
    pane.current?.querySelector<HTMLElement>("article.nc, .nc-gone, .all-clear, .nc-none")?.focus({ preventScroll: true });
  });
  const preview = !glance && !whole && allOn.current;
  const columns = useDecisionColumns(pane, preview);
  columnsAt.current = preview ? columns : Infinity;
  const nextPlacement = useNextPlacement(pane, preview);
  const stripSlot = usePaneSlot(pane, STRIP_ROOM, false);
  useLevelRows(pane);
  useLayoutEffect(() => {
    if (allLeaves) pane.current?.querySelector<HTMLElement>("article.nc, .nc-gone, .nc-item > .nc-jump, .all-clear, .nc-none")?.focus();
  });
  useLayoutEffect(() => {
    if (!fewer.current) return;
    fewer.current = false;
    allBtn.current?.scrollIntoView?.({ block: "nearest" });
  });
  useLayoutEffect(() => {
    const to = land.current;
    if (to === null) return;
    land.current = null;
    if (typeof to === "object") {
      const card = [...itemsOf(hold.list.el())].find((li) => li.dataset.key === to.key)?.querySelector<HTMLElement>("article.nc");
      if (card) {
        focusStop(card, to.how && to.how !== "scroll" ? { preventScroll: true } : undefined);
        if (to.how === "target") card.querySelector(".nc-target")?.scrollIntoView({ block: "nearest" });
        to.swap?.(card);
        return;
      }
      const all = pane.current ? showAllFor(pane.current, to.key) : null;
      if (!all) return;
      all.click();
      land.current = to;
      return;
    }
    if (to === "card") {
      const first = hold.list.el()?.querySelector<HTMLElement>("article.nc");
      if (first) focusStop(first, settle(first));
      return;
    }
    pane.current?.querySelector<HTMLElement>(`.nc-alert[data-notice="${to}"] button`)?.focus();
  });
  useEffect(() => {
    const scroller = clearLine.current?.closest<HTMLElement>(".pane-body");
    if (!lineAt || !scroller) return;
    let seen = [scroller.clientWidth, scroller.clientHeight];
    let turned = false;
    let frame = 0;
    const measure = () => {
      const line = clearLine.current;
      const c = clear.current;
      const grow = turned;
      turned = false;
      if (!line || !c) return;
      const body = scroller.getBoundingClientRect();
      const r = line.getBoundingClientRect();
      const top = r.top + scroller.scrollTop;
      const over = grow ? dockOver(line, r.bottom > body.top + 1 ? r.top : top) : 0;
      const h = Math.max(0, Math.min(Math.max(c.h, over), roomBelow(line, top, body)));
      if (h === c.h) return;
      clear.current = h ? { ...c, h } : null;
      bump();
    };
    const fit = () => {
      const size = [scroller.clientWidth, scroller.clientHeight];
      if (size[0] === seen[0] && size[1] === seen[1]) return;
      turned ||= size[0] !== seen[0];
      seen = size;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    };
    const watch = new ResizeObserver(fit);
    watch.observe(scroller);
    window.addEventListener("resize", fit);
    return () => {
      cancelAnimationFrame(frame);
      watch.disconnect();
      window.removeEventListener("resize", fit);
    };
  }, [lineAt]);
  useEffect(flushAskFolds);
  useLayoutEffect(() => {
    const f = focused.current;
    const root = pane.current;
    if (!f || !root) return;
    const items = itemsOf(root.querySelector(".nc-list"));
    const i = items.findIndex((el) => el.dataset.key === f.key);
    const active = document.activeElement;
    const lost = (!active || active === document.body) && !f.el.isConnected;
    if (i >= 0) {
      f.at = i;
      if (lost) hold.place(items[i]?.querySelector<HTMLElement>(".nc-gone, :scope > .nc-jump"), { preventScroll: true });
      return;
    }
    if (!lost) return;
    focused.current = null;
    if (glance === "phone" && !whole && keyed.has(f.key)) {
      const preview = [...(overview?.querySelectorAll<HTMLElement>("[data-request-key]") ?? [])].find(el => el.dataset.requestKey === f.key);
      const target = preview ?? allBtn.current;
      if (target) focusStop(target);
      return;
    }
    const next = items[Math.min(Math.max(f.at, 0), items.length - 1)];
    const to = next?.querySelector<HTMLElement>("article.nc, .nc-gone, :scope > .nc-jump") ?? root.querySelector<HTMLElement>(".all-clear, .nc-none");
    hold.place(to, settle(to));
  });
  useLayoutEffect(() => {
    wasHeld.current = held;
    asked.current = false;
    const from = firsts.current;
    firsts.current = null;
    const ul = hold.list.el();
    const chipsNow = new Map([...(pane.current?.querySelectorAll<HTMLElement>("[data-jump-key]") ?? [])].map((el) => {
      const r = el.getBoundingClientRect();
      return [el.dataset.jumpKey ?? "", { x: r.left, y: r.top }] as const;
    }));
    queueMicrotask(() => (chips.current = chipsNow));
    for (const li of itemsOf(ul)) {
      const k = li.dataset.key;
      const h = li.getBoundingClientRect().height;
      if (k && h && li.dataset.gone === undefined) sizes.current.set(k, h);
    }
    if (!from || !ul) return;
    const to = boxesOf(ul);
    const t = Date.now();
    const still = calm();
    const front = topRow(ul);
    for (const li of itemsOf(ul)) {
      const k = li.dataset.key ?? "";
      const a = from.get(k);
      const b = to.get(k);
      if (!b || (a && Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1)) continue;
      guard.current.set(k, t + GUARD_MS);
      const chip = !a && front.includes(li) && chips.current.get(k);
      if (chip && !still && typeof li.animate === "function") li.animate([{ transform: `translateY(${chip.y - b.y}px)`, opacity: 0 }, { transform: "none", opacity: 1 }], timing("move"));
      if (a && !still && typeof li.animate === "function") {
        const across = !glance && k === stepping.current ? 0 : a.x - b.x;
        li.animate([{ transform: `translate(${across}px, ${a.y - b.y}px)` }, { transform: "none" }], { duration: MOVE_MS, easing: "ease-out" });
      }
    }
  });
  const hasList = slots.length > 0;
  useEffect(() => {
    const box = hold.list.el()?.closest<HTMLElement>(".pane-body");
    if (!box || typeof ResizeObserver === "undefined") return;
    const scroll = box.closest<HTMLElement>(".phone-page, [data-navigate-scroll]");
    const place = () => {
      if (!box.getClientRects().length) return null;
      const y = box.getBoundingClientRect().top;
      return { y, offset: y + (scroll?.scrollTop ?? 0) };
    };
    let top = place();
    const check = () => {
      const now = place();
      if (top && now && Math.abs(now.y - top.y) >= 1 && Math.abs(now.offset - top.offset) >= 1) shifted.current = Date.now() + GUARD_MS;
      top = now;
    };
    const watch = new ResizeObserver(check);
    watch.observe(box);
    return () => watch.disconnect();
  }, [hasList, glance, overview]);
  const guardClick = (e: MouseEvent<HTMLUListElement>) => {
    menuOn.onClickCapture(e);
    if (e.detail === 0 || e.isPropagationStopped()) return;
    const k = (e.target as Element).closest<HTMLElement>(".nc-item")?.dataset.key;
    if (!k || (e.target as Element).closest(".nc-undo") || Math.max(guard.current.get(k) ?? 0, shifted.current) <= Date.now()) return;
    e.preventDefault();
    e.stopPropagation();
  };

  const trackFocus = (e: FocusEvent<HTMLDivElement>) => {
    const id = e.target.closest(".nc-menu")?.id;
    const opener = id ? [...(pane.current?.querySelectorAll("[aria-controls]") ?? [])].find((b) => b.getAttribute("aria-controls") === id) : null;
    const li = (opener ?? e.target).closest<HTMLElement>(".nc-item");
    const key = li?.dataset.key;
    focused.current = key && li ? { key, at: itemsOf(li.parentElement).indexOf(li), el: e.target } : null;
  };

  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget;
    const root = e.currentTarget;
    if (to instanceof Element) {
      if (!root.contains(to) && !to.closest('dialog, [role="dialog"], [role="menu"]')) focused.current = null;
      return;
    }
    const from = e.target;
    window.setTimeout(() => {
      if (from.isConnected && !root.contains(document.activeElement)) focused.current = null;
    }, 0);
  };

  const dismissNotice = (btn: HTMLButtonElement, id: number) => {
    const note = btn.closest(".nc-alert");
    const near = [note?.nextElementSibling, note?.previousElementSibling].find((el) => el?.matches(".nc-alert:not(.sr)"));
    const next = btn === document.activeElement ? (near?.querySelector<HTMLElement>("button") ?? pane.current?.querySelector<HTMLElement>(".nc, .nc-gone, .all-clear, .nc-none")) : null;
    store.dismissNotice(id);
    next?.focus();
  };

  const first = glance ? slots[0] : undefined;
  const leadSlot = first && "card" in first && !first.stale ? first : null;
  const cutOff = useCutOff(pane, leadSlot?.key ?? null);
  const [keepLead, setKeepLead] = useState({ pointer: false, focus: false });
  const showLead = glance !== "phone" && !!leadSlot && (cutOff || keepLead.pointer || keepLead.focus);
  useEffect(() => {
    if (!showLead) setKeepLead((k) => (k.pointer || k.focus ? { pointer: false, focus: false } : k));
  }, [showLead]);
  const queue = flowOn && !flowError ? flow : null;
  const calmLive = useMemo(() => (board ? calmSummary(board, queue, attention ?? null, now) : null), [board, queue, attention, now]);
  const calmKept = useRef<{ summary: CalmSummary; read: boolean } | null>(null);
  if (!held || !calmKept.current?.read) calmKept.current = calmLive && { summary: calmLive, read: !flowOn || !!flow || !!flowError };
  const calmData = held && calmLive && calmKept.current ? heldSummary(calmKept.current.summary, calmLive, queue) : calmLive;
  if (!board || !tree) return <p className="pane-note">Loading the board.</p>;
  const cardIds = new Set(listed.flatMap((x) => ("card" in x ? [x.card.id] : [])));
  const kept = store.keptDrafts().filter((d) => !keyed.has(d.key) && !cardIds.has(d.id));
  bareLast.current = !slots.length && !kept.length && !snoozed.length && !full.length;
  const goneOnly = !kept.length && slots.every((x) => "gone" in x && !x.changed && !store.draft(x.key));
  const freeMark = { [HOLD_FREE]: "" };
  const fold = allOn.current && slots.length ? (
    <button
      ref={allBtn}
      type="button"
      className="nc-btn nc-quiet nc-all"
      aria-label={whole ? undefined : `Show all ${slots.length}`}
      aria-expanded={whole}
      aria-controls={listId}
      aria-disabled={canFold ? undefined : true}
      data-hidden={JSON.stringify(hidden)}
      onClick={canFold ? toggleAll : undefined}
    >
      {whole ? "Show fewer" : "Show all"}
    </button>
  ) : null;
  const rows: (Slot | "fold")[] = [...listed];
  if (allOn.current && !glance) rows.splice(whole || selected ? rows.length : columns, 0, "fold");
  const nudged = (e: PointerEvent) => {
    const at = resting.current;
    if (!at) return;
    at.x ??= e.clientX;
    at.y ??= e.clientY;
    if (Math.hypot(e.clientX - at.x, e.clientY - at.y) < NUDGE) return;
    resting.current = null;
    for (const x of trail) stepped.current.add(x.key);
    bump();
  };
  const jump = (key: string, from: HTMLElement) => {
    if (!backTo(key, "scroll", choosing ? from : undefined)) return;
    if (choosing) setPick(key);
    else if (unlistedKey(key)) setWhole(true);
    shifted.current = Date.now() + GUARD_MS;
  };
  const due = glance ? [] : slots.flatMap((x) => (waits(x) && "card" in x ? [x] : []));
  const oldest = due.reduce<(typeof due)[number] | null>((a, x) => (!a || Date.parse(x.card.at) < Date.parse(a.card.at) ? x : a), null);
  const longest = due.length > 1 ? oldest?.key : null;
  const upcoming = !preview ? [] : selected ? slots.filter(x => !listedKeys.current.has(x.key)) : slots.slice(columns);
  const upNext = upcoming.slice(0, columns >= 3 ? 4 : 6);
  const waitingNext = upcoming.filter(waits).length;
  const goNext = () => {
    const target = pane.current?.querySelector<HTMLElement>(".nc-next button:not(:disabled)");
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: "nearest", behavior: calm() ? "instant" : "smooth" });
  };
  const stripHold = { onPointerEnter: hold.also.onPointerEnter, onPointerLeave: inFrame(hold.also.onPointerLeave), onPointerDown: hold.also.onPointerDown, onPointerOver: hold.also.onPointerOver };
  const strip =
    slots.length || heldWord ? (
      <div ref={hold.also.ref} className="nc-strip" {...(stripSlot ? stripHold : {})}>
        {slots.length && !phone ? <Trail sent={trail} flights={flights} /> : null}
        {stripSlot && nextPlacement === "shortcut" && waitingNext > 0 && !trail.length && !heldWord && !talkWord && !counted.length && !reorder ? (
          <button className="nc-go-next" type="button" onClick={goNext} aria-controls={listId}>
            Up next <span className="num">{waitingNext}</span> <Icon name="expand" small />
          </button>
        ) : null}
        {heldWord ? (
          <button type="button" className="nc-new" data-urgent={urgent ? "" : undefined} aria-label={`Show ${heldWord} in Needs you`} onClick={showHeld}>
            {heldWord}
          </button>
        ) : null}
        {talkWord ? (
          <button type="button" className="nc-new nc-talk" aria-label={`Show ${plural(talk, "card update", "card updates")} in Needs you`} onClick={showTalk}>
            {talkWord}
          </button>
        ) : null}
        {counted.length ? (
          <button type="button" className="nc-notes" aria-label={`Show ${plural(counted.length, "reply", "replies")} not sent`} onClick={showNotices}>
            {plural(counted.length, "reply", "replies")} not sent
          </button>
        ) : null}
        {reorder && !heldWord ? <span className="nc-wait">Order updates when you move away</span> : null}
      </div>
    ) : null;
  const calmMode: "offline" | "filtered" | "clear" | "virgin" = all.length > arrivals.length
    ? "filtered"
    : offline
      ? "offline"
      : filter.on
        ? "filtered"
        : calmData?.virgin
          ? "virgin"
          : "clear";
  const empty = !glance && !phone && calmMode === "clear" && !stale && !strip && !board.cards.length && !fails.length && !kept.length;
  const singleAside =
    !glance &&
    !phone &&
    !whole &&
    slots.length === 1 &&
    "card" in slots[0]! &&
    !slots[0]!.stale &&
    !allOn.current &&
    !filter.on &&
    !!calmData &&
    !calmData.virgin;
  return (
    <div ref={pane} className="nc-pane" data-fit="" data-empty={empty ? "" : undefined} data-glance={glance ? "" : undefined} onFocus={trackFocus} onBlur={untrack}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {strip && stripSlot ? createPortal(strip, stripSlot) : null}
      <div ref={hold.body.ref} className="nc-hold" data-motion-held={held ? "" : undefined} data-single-aside={singleAside && calmData ? "" : undefined} onPointerEnter={hold.body.onPointerEnter} onPointerLeave={inFrame(hold.body.onPointerLeave)} onPointerDown={hold.body.onPointerDown} onPointerOver={hold.body.onPointerOver}>
        {fails.map((n) => {
          const shownFull = full.includes(n);
          return (
            <p key={n.id} className={shownFull ? "nc-alert is-fail" : "sr"} role="alert" data-notice={n.id}>
              {shownFull ? <Icon name="blocker" small /> : null}
              <span className="nc-alert-text">{n.text}</span>
              {shownFull ? <IconButton icon="dismiss" small label="Dismiss this notice" className="nc-btn nc-quiet nc-ic" onClick={(e) => dismissNotice(e.currentTarget, n.id)} /> : null}
            </p>
          );
        })}
        {glance ? <GlanceLine fold={fold} tally={tally} offline={offline} stale={stale} shown={slots.length} hiddenAll={all.length - sorted.length} refused={fails.length} free={slots.length ? {} : freeMark} snoozed={<SnoozedGroup cards={snoozed} now={now} announce={announce} onBack={backTo} held={held} inline />} lead={showLead && leadSlot ? (
              <button
                type="button"
                className="nc-jump nc-glance-jump"
                onClick={(e) => backTo(leadSlot.key, e.detail > 0 ? "still" : "target")}
                onPointerEnter={() => setKeepLead((k) => ({ ...k, pointer: true }))}
                onPointerLeave={() => setKeepLead((k) => ({ ...k, pointer: false }))}
                onFocus={() => setKeepLead((k) => ({ ...k, focus: true }))}
                onBlur={() => setKeepLead((k) => ({ ...k, focus: false }))}
              >
                <JumpLabel card={leadSlot.card} now={now} title={ticketTitle(ticketOf(leadSlot.card, tree ?? []))} />
              </button>
            ) : null} /> : null}
        {strip && !stripSlot ? strip : null}
        {slots.length && clear.current ? (
          <div ref={clearLine} className="nc-clear" style={{ blockSize: clear.current.h }}>
            <span className="nc-gone-text">{clear.current.text}</span>
          </div>
        ) : null}
        {slots.length ? (
          <>
            <ul ref={hold.list.ref} id={listId} className="nc-list" aria-label="Needs you" data-pin={nextPlacement === "pinned" ? "" : undefined} {...menuOn} onClickCapture={guardClick} onPointerMove={glance ? undefined : nudged}>
              {rows.map((x) => {
                if (x === "fold") {
                  return (
                    <li key="fold" role="none" data-fit-through={preview && rows.at(-1) !== "fold" ? "" : undefined} className={whole || glance ? "nc-fold" : "nc-inline-next"}>
                      <div className="nc-next" role="group" aria-label={whole ? undefined : "Up next"}>
                        {preview ? <span className="nc-next-head">Up next{upcoming.length ? <span className="nc-total num">{upcoming.length} more</span> : null}</span> : null}
                        {upNext.map((item) => <DecisionJump key={item.key} slot={item} now={now} title={"card" in item ? ticketTitle(ticketOf(item.card, tree ?? [])) : ""} jump={jump} />)}
                        {fold}
                      </div>
                    </li>
                  );
                }
                if ("gone" in x) {
                  const h = sizes.current.get(x.key);
                  const text = store.draft(x.key);
                  return (
                    <li key={x.key} className="nc-item" data-key={x.key} data-gone="" data-fit-row="">
                      <div className="nc-gone" role="group" tabIndex={-1} aria-label={x.gone} style={h ? { blockSize: h } : undefined} {...(goneOnly ? freeMark : {})}>
                        <span className="nc-gone-text">{x.gone}</span>
                        {bnShown?.cardId === x.id ? <BottleneckBadge who={x.id} text={bnShown.text} /> : null}
                        {x.changed ? (
                          <button
                            type="button"
                            className="nc-btn nc-quiet"
                            aria-label={`Show the new card for ${x.id}`}
                            data-reveal={x.id}
                            onClick={() => {
                              reveal.current.add(x.key);
                              asked.current = true;
                              bump();
                            }}
                          >
                            Show the new card
                          </button>
                        ) : null}
                        {text ? <KeptDraftLine draft={{ key: x.key, id: x.id, text, about: store.keptDrafts().find((d) => d.key === x.key)?.about ?? "" }} announce={announce} onDrop={bump} /> : null}
                      </div>
                    </li>
                  );
                }
                const { card, stale, key } = x;
                const inst = cardInstance(card);
                const send = sends.find((s) => s.id === card.id && s.inst === inst) ?? null;
                return (
                  <li key={key} className="nc-item" data-key={key} data-fit-row="" data-fit-lead={top?.key === key ? "" : undefined} data-stale={stale ? "" : undefined} data-arrive={(arriving.current.get(key) ?? 0) > at ? "" : undefined}>
                    <NeedsTile
                      card={card}
                      ask={asks.get(key) ?? parseAsk(card, true)}
                      send={send}
                      title={ticketTitle(ticketOf(card, tree))}
                      bottleneck={bnShown?.cardId === card.id ? bnShown : null}
                      offline={offline}
                      undoSecs={board.service.undoSecs || DEFAULT_UNDO_SECS}
                      now={now}
                      announce={announce}
                      openFull={openFull}
                      acts={tileActs}
                      held={held}
                      onMenu={onCardMenu}
                      stale={stale}
                      group={stale ? null : sameCause(card, causes)}
                      behind={glance ? null : behindOf(card, fx, tree)}
                      longest={key === longest}
                      onSent={onSent}
                      onUndone={setPick}
                    />
                  </li>
                );
              })}
            </ul>
            {singleAside && calmData ? <NeedsSingleAside summary={calmData} offline={offline} /> : null}
          </>
        ) : glance ? null : calmData ? (
          <NeedsCalm
            mode={calmMode}
            summary={calmData}
            hiddenCount={Math.max(0, all.length - arrivals.length)}
            filterOn={filter.on}
            offline={offline}
            lastLiveAt={lastLiveAt}
            phone={!!phone}
            trail={<Trail sent={trail} flights={flights} row />}
            freeMark={freeMark}
          />
        ) : null}
        {phone && slots.length ? <Trail sent={trail} flights={flights} /> : null}
        {glance ? null : <SnoozedGroup cards={snoozed} now={now} announce={announce} onBack={backTo} />}
        {kept.length ? (
          <ul className="nc-kept-list" aria-label="Kept drafts">
            {kept.map((d) => (
              <li key={d.key}>
                <KeptDraftLine draft={d} announce={announce} onDrop={bump} />
              </li>
            ))}
          </ul>
        ) : null}
        {menu}
      </div>
    </div>
  );
}

export function useNeedsYouHold(): boolean {
  const { live, noted } = useDictSlots();
  return [live, ...noted].some((slot) => slot?.startsWith(REPLY_SLOT));
}

export function useNeedsYouSummary(): PaneSummary {
  const a = useAttention();
  const refused = useBoard((s) => s.notices.filter((n) => n.tone === "fail").length);
  const filter = useBoardFilter();
  const glance = useGlance();
  const offline = useBoard((s) => s.connection !== "live");
  const stale = useBoard(isStale);
  return useMemo(() => {
    if (!a) return { count: null, text: "Loading", urgency: null };
    if (glance && (offline || stale) && !a.due.some(filter.card)) return { count: null, text: offline ? "Offline" : "Stale", urgency: null };
    const cards = a.due.filter(filter.card);
    const count = filter.count(cards.length, a.due.length);
    const blockers = cards.filter(isFail).length;
    if (blockers > 0 || refused > 0) {
      const asks = cards.length - blockers;
      return tallied(count, [
        { tone: "blocker", n: refused, word: "to check" },
        { tone: "blocker", n: blockers, word: blockers === 1 ? "blocker" : "blockers" },
        { tone: "gate", n: asks, word: asks === 1 ? "decision" : "decisions" },
      ]);
    }
    if (cards.length > 0) return { count, text: "Waiting", urgency: "gate" };
    if (a.due.length > 0) return { count, text: "None match", urgency: null };
    const pending = a.pending.filter(filter.card).length;
    if (pending > 0) return { count, text: pending === 1 ? "1 reply pending" : `${pending} replies pending`, urgency: null };
    return { count, text: "All clear", urgency: "clear" };
  }, [a, filter, refused, glance, offline, stale]);
}
