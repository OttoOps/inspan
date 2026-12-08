import { useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FormEvent, type FocusEvent, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { cardInstance, cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { Icon, type IconName } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { useBoardFilter } from "../filter/FilterProvider";
import { useOpenRun } from "../graph/RunDialog";
import type { PaneSummary } from "../layout/registry";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import type { CardSend, Notice } from "../store/store";
import { age, bottleneckOf, cardName, FlowIndex, isFail, isMergeGate, parseAsk, plain, refKey, safeUrl, sortCards, ticketOf, ticketTitle, tileAsk, tileKey, tileKind, toneOf, untok, type Ask } from "./needs";
import { AGE_TICK_MS, useNow } from "./hooks";
import { splitLabel } from "./markdown";
import { useOpenFull } from "./FullMessage";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import "./needs.css";
import { REPLY_EVENT, RefTab, RefText, RefTime, TicketGo } from "./RefChip";
import { ctlItem } from "./rowItems";
import { GONE_MS, useLiveEdge } from "./liveEdge";
import { flashMs } from "./NewIssues";
import { focusStop } from "../layout/rowNav";
import { DictBox, MicButton, useDictSlot, useDictSlots, useOptionalDictation, useOptionalDictSnapshot } from "../voice/Voice";

export const REPLY_SLOT = "reply:";
const GONE = "gone";

const UNDO_TICK_MS = 100;

type Announce = (text: string) => void;

interface TileActs {
  reply: () => void;
  dismiss: () => void;
}

type ActsMap = Map<string, { current: TileActs }>;

type Slot = { key: string; card: PlacedCard; stale: boolean } | { key: string; gone: string };

const quote = (s: string) => `“${s}”`;

export interface TileText {
  heading: string;
  lead: string;
  rest: string;
  said: string;
}

export function tileText(card: PlacedCard, ask: Ask, title: string): TileText {
  const heading = title || splitLabel(card.label)?.title || "";
  const short = tileAsk(card, ask.ask || "");
  const lead = heading || short || ask.detail || card.id;
  const rest = heading ? short || (isMergeGate(card) ? "" : ask.detail) : "";
  return { heading, lead, rest, said: heading ? rest : short || ask.detail };
}

export function ThreadLink({
  href,
  label,
  children,
  role,
  tabIndex,
  onPicked,
}: {
  href: string;
  label: string;
  children: ReactNode;
  role?: "menuitem";
  tabIndex?: number;
  onPicked?: () => void;
}) {
  const store = useBoardStore();
  const click = (e: MouseEvent<HTMLAnchorElement>) => {
    onPicked?.();
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    if (store.openThread(href)) e.preventDefault();
  };
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" aria-label={label} role={role} tabIndex={tabIndex} onClick={click}>
      {children}
    </a>
  );
}

function UndoBar({ until, ms }: { until: number; ms: number }) {
  const fill = useRef<HTMLSpanElement>(null);
  const secs = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const paint = () => {
      const left = Math.max(0, until - Date.now());
      if (fill.current) fill.current.style.transform = `scaleX(${ms > 0 ? (left / ms).toFixed(3) : "0"})`;
      if (secs.current) secs.current.textContent = `${Math.ceil(left / 1000)}s`;
    };
    paint();
    const timer = setInterval(paint, UNDO_TICK_MS);
    return () => clearInterval(timer);
  }, [until, ms]);
  return (
    <span className="nc-undo-bar" aria-hidden="true">
      <span className="nc-undo-track" aria-hidden="true">
        <span className="nc-undo-fill" ref={fill} />
      </span>
      <span className="nc-undo-secs num" aria-hidden="true" ref={secs} />
    </span>
  );
}

type MenuItem = { key: string; label: string; icon: IconName; aria?: string; href?: string; disabled?: boolean; onSelect?: (from: HTMLElement) => void };

function MoreMenu({ name, items }: { name: string; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const mid = useId();

  const entries = () => [...(menu.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
  const close = (back: boolean) => {
    setOpen(false);
    if (back) btn.current?.focus();
  };

  useLayoutEffect(() => {
    if (open) entries()[0]?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!menu.current?.contains(t) && !btn.current?.contains(t)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const all = entries();
    const at = all.indexOf(document.activeElement as HTMLElement);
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
    } else if (e.key === "Tab") setOpen(false);
  };

  const pick = (item: MenuItem) => {
    if (item.disabled) return;
    const from = btn.current;
    setOpen(false);
    if (from) item.onSelect?.(from);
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
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" && !open) {
            e.preventDefault();
            setOpen(true);
          }
        }}
      />
      {open ? (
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
        </div>
      ) : null}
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
  stale?: boolean;
}

function NeedsTile({ card, ask, send, title, bottleneck, offline, undoSecs, now, announce, openFull, acts, stale = false }: TileProps) {
  const store = useBoardStore();
  const dict = useOptionalDictation();
  const dictSnap = useOptionalDictSnapshot();
  const key = cardKey(card);
  const slot = REPLY_SLOT + key;
  const dictating = dictSnap.session?.slot === slot || !!dictSnap.notes[slot];
  const [draft, setDraftText] = useState(() => store.draft(key));
  const [replying, setReplying] = useState(() => draft !== "");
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
  const undoBtn = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const refocus = useRef<"undo" | "act" | "reply" | null>(null);
  const owns = useRef(false);
  const tone = toneOf(card);
  const who = card.label ?? card.id;
  const name = cardName(card);
  const waiting = send !== null && send.phase !== "failed";
  const blocked = offline || waiting || stale;
  const answerable = !!(card.ticket || card.flow);
  const options = answerable ? card.options : [];
  const primary = options.length === 0 && card.kind !== "report" && !!card.ticket;
  const tkey = tileKey(card.label);
  const { heading, lead, rest } = tileText(card, ask, title);
  const actHeight = useRef(0);
  const [whole, setWhole] = useState(false);

  const setDraft = (value: string) => {
    setDraftText(value);
    store.setDraft(key, value);
  };

  useLayoutEffect(() => {
    const was = phase.current;
    phase.current = send?.phase ?? null;
    const lost = !document.activeElement || document.activeElement === document.body;
    if ((was === "waiting" || was === "sending") && send?.phase !== was && owns.current && lost && !refocus.current) {
      const reply = send?.phase === "failed" ? root.current?.querySelector<HTMLElement>(".nc-act button") : null;
      (reply ?? root.current)?.focus();
      owns.current = false;
    }
    if (!send || send.phase === "failed") owns.current = false;
  });

  useLayoutEffect(() => {
    const want = refocus.current;
    if (!want) return;
    refocus.current = null;
    if (want === "undo") undoBtn.current?.focus();
    else if (want === "reply") input.current?.focus();
    else root.current?.querySelector<HTMLElement>(".nc-act button")?.focus();
  });

  const start = (kind: "answer" | "dismiss", text: string) => {
    if (blocked) return;
    actHeight.current = root.current?.querySelector<HTMLElement>(".nc-act")?.offsetHeight ?? 0;
    setWhole(false);
    const pending = kind === "answer" ? store.answerCard(card, text) : store.dismissCard(card);
    if (!pending) return;
    if (root.current?.contains(document.activeElement) || document.activeElement === document.body) refocus.current = "undo";
    const secs = `${undoSecs} ${undoSecs === 1 ? "second" : "seconds"}`;
    announce(`${kind === "dismiss" ? `Dismissing ${card.id}` : `Sending ${quote(text)} to ${who}`} in ${secs}. Undo to cancel.`);
  };

  const undo = () => {
    if (!store.undo(key)) return;
    refocus.current = "act";
    announce(`Cancelled. Nothing was sent for ${card.id}.`);
  };

  const openReply = () => {
    if (!card.ticket) return;
    if (input.current) {
      input.current.focus();
      return;
    }
    refocus.current = "reply";
    setReplying(true);
  };

  const send_ = () => {
    const text = (input.current?.value ?? draft).trim();
    if (text && card.ticket) start("answer", text);
  };

  const openReplyNow = useRef(openReply);
  openReplyNow.current = openReply;
  const self = useRef<TileActs>({ reply: openReply, dismiss: () => start("dismiss", "") });
  self.current = { reply: openReply, dismiss: () => start("dismiss", "") };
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
    el.addEventListener(REPLY_EVENT, on);
    return () => el.removeEventListener(REPLY_EVENT, on);
  }, []);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (dict?.submitLater(slot)) return;
    send_();
  };

  useDictSlot(slot, {
    label: `Dictate a reply to ${name}`,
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
    submit: send_,
    focus: () => input.current?.focus(),
    holds: (el) => !!root.current?.contains(el),
    inst: () => {
      const now = store.getState().board?.cards.find((c) => c.id === card.id);
      return now ? cardInstance(now) : GONE;
    },
    blocked: () => (stale ? "this decision changed or closed" : card.ticket ? "" : "this card has no ticket to answer"),
  });

  const escape = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== "Escape" || draft || dictating) return;
    e.preventDefault();
    e.stopPropagation();
    setReplying(false);
    root.current?.querySelector<HTMLElement>(".nc-act button")?.focus();
  };

  const link = safeUrl(card.link);
  const review = ask.link && safeUrl(ask.link.href) ? ask.link : null;
  const sent = send?.phase === "sent";
  const what = !send
    ? ""
    : send.kind === "dismiss"
      ? `${sent ? "Dismissed" : "Dismissing"} ${card.id}`
      : `${sent ? "Sent" : "Sending"} ${quote(send.text)} to ${who}`;

  const items: MenuItem[] = [
    { key: "full", label: "Full message", icon: "message", aria: `Full message for ${name}`, disabled: stale, onSelect: (from) => openFull(card, from) },
    ...(review ? [{ key: "review", label: review.text, icon: "prs" as const, aria: `${review.text} for ${name}`, href: review.href }] : []),
    ...(link ? [{ key: "thread", label: card.worker ? `Open ${card.worker.label}` : "Open the thread", icon: "open" as const, aria: `Open thread ${card.worker?.label ?? card.label ?? ""} for ${card.id}`, href: link }] : []),
    ...(card.ticket ? [{ key: "reply", label: "Reply in your own words", icon: "reply" as const, aria: `Reply in your own words to ${name}`, onSelect: openReply }] : []),
    { key: "dismiss", label: "Dismiss", icon: "dismiss", aria: `Dismiss ${name}`, disabled: blocked, onSelect: () => start("dismiss", "") },
  ];

  const ageText = age(card.at, now) || card.atLocal;
  const label = `${card.label ?? "No ticket"}, ${untok(lead)}`;

  return (
    <RefTime at={card.at}>
    <article
      ref={root}
      tabIndex={-1}
      className={`nc k-${tone}${stale ? " nc-stale" : ""}`}
      data-card={stale ? undefined : card.id}
      data-stale={stale ? "" : undefined}
      data-kind={card.kind}
      data-inspected={isInspected(inspected, target) ? "true" : undefined}
      aria-label={label}
    >
      <p className="nc-top nc-open" onClick={openDetails}>
        {tkey ? (
          <>
            <span className="nc-num num">{tkey.num}</span>
            {tkey.repo ? <span className="nc-repo">{tkey.repo}</span> : null}
          </>
        ) : (
          <span className="nc-repo nc-nokey">{card.label ?? "No ticket"}</span>
        )}
        <span className={`nc-kind is-${tone}`}>
          {tone === "fail" ? <Icon name="blocker" small /> : null}
          {tileKind(card)}
        </span>
      </p>
      {waiting && send ? (
        <div
          className="nc-sending"
          data-phase={send.phase}
          style={actHeight.current ? { minHeight: actHeight.current } : undefined}
          onFocus={() => (owns.current = true)}
          onBlur={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) owns.current = false;
          }}
        >
          <button type="button" className="nc-what" aria-expanded={whole} data-open={whole ? "true" : undefined} onClick={() => setWhole((v) => !v)}>
            {sent ? `${what}. Waiting for the ticket.` : what}
          </button>
          {send.phase === "waiting" ? (
            <>
              <button
                ref={undoBtn}
                type="button"
                className="nc-btn nc-undo"
                aria-label={`Undo ${send.kind === "dismiss" ? `dismiss of ${card.id}` : `reply ${quote(send.text)} to ${card.id}`}`}
                onClick={undo}
              >
                Undo
              </button>
              <UndoBar until={send.until} ms={send.ms} />
            </>
          ) : null}
        </div>
      ) : (
        <div className="nc-act">
          {options.length || primary ? (
            <span className="nc-opts">
              {options.map((o, i) => (
                <button
                  key={o}
                  type="button"
                  data-opt={i + 1}
                  className="nc-btn nc-answer"
                  aria-label={`${o}, reply to ${name}`}
                  aria-disabled={blocked ? "true" : undefined}
                  title={o}
                  onClick={() => start("answer", o)}
                >
                  {o}
                </button>
              ))}
              {primary ? (
                <button type="button" className="nc-btn nc-answer" aria-label={`Reply with decision to ${name}`} aria-expanded={replying} onClick={openReply}>
                  Reply with decision
                </button>
              ) : null}
            </span>
          ) : null}
          <span className="nc-tail">
            {card.run?.epic ? (
              <button
                type="button"
                className="nc-btn nc-quiet"
                data-part="runbtn"
                aria-label={`Preview the run over ${card.label || "the epic"}'s sub-issues`}
                aria-disabled={blocked ? "true" : undefined}
                onClick={(e) => {
                  if (!blocked && card.run) openRun({ kind: "epic", epic: card.run.epic }, e.currentTarget);
                }}
              >
                Preview run…
              </button>
            ) : null}
            <span className="nc-age num" title={card.atLocal || undefined}>
              {ageText}
            </span>
            <MoreMenu name={name} items={items} />
          </span>
        </div>
      )}
      {replying && (!waiting || dictating) ? (
        <form className="nc-reply" onSubmit={submit}>
          <input
            ref={input}
            type="text"
            autoComplete="off"
            aria-label={`Reply to ${name}`}
            placeholder="Reply in your own words"
            value={draft}
            onChange={(e) => {
              setDraft(e.target.value);
              dict?.typed(slot);
            }}
            onKeyDown={escape}
          />
          {dict ? <MicButton slot={slot} label={`Dictate a reply to ${name}`} /> : null}
          <button type="submit" className="nc-btn" aria-label={`Send reply to ${name}`} aria-disabled={blocked ? "true" : undefined}>
            Send
          </button>
          {dict ? <DictBox slot={slot} onFocusField={() => input.current?.focus()} /> : null}
        </form>
      ) : null}
      {send?.phase === "failed" ? (
        <p className="nc-err" role="alert">
          {send.error}
        </p>
      ) : null}
      <RefTab.Provider value={-1}>
        <p className="nc-title nc-open" title={heading ? untok(lead) : plain(card.text)} onClick={openDetails}>
          <RefText text={lead} />
        </p>
      </RefTab.Provider>
      <div className="nc-body">
        <RefTab.Provider value={-1}>
          <p className="nc-q nc-open" title={rest ? plain(card.text) : undefined} onClick={openDetails}>
            {rest ? <RefText text={rest} /> : null}
          </p>
        </RefTab.Provider>
        {stale ? null : (
          <IconButton icon="message" label="Open full message" className="nc-btn nc-quiet nc-full" aria-haspopup="dialog" onClick={(e) => openFull(card, e.currentTarget)} />
        )}
        {bottleneck ? (
          <p className="nc-bn">
            <span className="nc-btag">Top bottleneck:</span>
            <span className="nc-bchain" title={bottleneck.text}>
              {bottleneck.text}
            </span>
            {stale ? null : (
              <button type="button" className="nc-btn nc-quiet nc-bnbtn" aria-label={`Inspect ${card.label || card.id}, the top bottleneck`} onClick={(e) => inspect(bottleneck.target, e.currentTarget)}>
                Inspect
              </button>
            )}
          </p>
        ) : null}
      </div>
    </article>
    </RefTime>
  );
}

function DoneToast({ notice, onDismiss }: { notice: Notice; onDismiss: (btn: HTMLButtonElement, id: number) => void }) {
  const { id, text, seq } = notice;
  const lead = notice.lead && text.startsWith(notice.lead) ? notice.lead : text;
  const said = text.slice(lead.length).trim();
  const store = useBoardStore();
  const hover = useRef(false);
  const focus = useRef(false);
  const hold = (h: boolean, f: boolean) => {
    const was = hover.current || focus.current;
    hover.current = h;
    focus.current = f;
    if (was !== (h || f)) store.holdNotice(id, h || f);
  };
  useEffect(() => () => store.holdNotice(id, false), [store, id]);
  return (
    <p
      className="nc-alert nc-toast is-done"
      role="status"
      onPointerEnter={() => hold(true, focus.current)}
      onPointerLeave={() => hold(false, focus.current)}
      onFocus={() => hold(hover.current, true)}
      onBlur={(e) => hold(hover.current, e.currentTarget.contains(e.relatedTarget as Node | null))}
    >
      <span className="nc-toast-main">
        <Icon name="clear" small />
        <span key={seq} className="nc-alert-text">
          {lead}
          {said ? (
            <>
              {" "}
              <span className="nc-toast-said">{said}</span>
            </>
          ) : null}
        </span>
      </span>
      <span className="nc-toast-acts">
        <a className="nc-toast-link" href="#activity">
          Activity &amp; Settled
        </a>
        <IconButton icon="dismiss" small label="Dismiss this notice" className="nc-btn nc-quiet nc-ic" onClick={(e) => onDismiss(e.currentTarget, id)} />
      </span>
    </p>
  );
}

export function NeedsYou() {
  const board = useBoard((s) => s.board);
  const flow = useBoard((s) => s.flow.data);
  const sends = useBoard((s) => s.sends);
  const offline = useBoard((s) => s.connection !== "live");
  const now = useNow(AGE_TICK_MS);
  const [said, setSaid] = useState("");
  const notices = useBoard((s) => s.notices);
  const store = useBoardStore();

  const announce = useCallback<Announce>((text) => setSaid(text), []);
  const open = useOpenFull();
  const openFull = useCallback((card: PlacedCard, from: HTMLElement) => open(cardKey(card), from), [open]);

  const cards = board?.cards;
  const tree = board?.tree;
  const flowOn = board?.flow === true;
  const fx = useMemo(() => new FlowIndex(flowOn ? flow : null), [flow, flowOn]);
  const filter = useBoardFilter();
  const all = useMemo(() => (cards && tree ? sortCards(cards, fx, tree) : []), [cards, tree, fx]);
  const sorted = useMemo(() => all.filter(filter.card), [all, filter]);
  const dictSnap = useOptionalDictSnapshot();
  const seen = useRef(new Map<string, { card: PlacedCard; at: number }>());
  const shown = useMemo(() => {
    const holding = new Set([dictSnap.session?.slot, ...Object.keys(dictSnap.notes)].filter((x): x is string => !!x?.startsWith(REPLY_SLOT)).map((x) => x.slice(REPLY_SLOT.length)));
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
  }, [all, sorted, dictSnap]);
  const edge = useLiveEdge<HTMLUListElement>();
  const prior = useRef<string[] | null>(null);
  const last = useRef(new Map<string, PlacedCard>());
  const gone = useRef(new Map<string, { text: string; until: number }>());
  const seenKeys = useRef<Set<string> | null>(null);
  const arriving = useRef(new Map<string, number>());
  const sig = useRef(filter.sig);
  const land = useRef(false);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const focused = useRef<{ key: string; at: number } | null>(null);
  if (sig.current !== filter.sig) {
    sig.current = filter.sig;
    prior.current = null;
    seenKeys.current = null;
  }
  const focusLeft = !!focused.current && !shown.some((x) => cardKey(x.card) === focused.current?.key);
  const at = Date.now();
  let held: PlacedCard[] = [];
  const slots: Slot[] = [];
  if (edge.live || focusLeft || !prior.current) {
    gone.current.clear();
    for (const x of shown) slots.push({ key: cardKey(x.card), ...x });
  } else {
    const cur = new Map(shown.map((x) => [cardKey(x.card), x]));
    const was = new Set(prior.current);
    const ids = new Set(prior.current.map((k) => last.current.get(k)?.id));
    const swaps = new Map<string, typeof shown>();
    for (const x of shown) {
      if (was.has(cardKey(x.card))) continue;
      if (ids.has(x.card.id)) swaps.set(x.card.id, [...(swaps.get(x.card.id) ?? []), x]);
      else if (!x.stale) held.push(x.card);
    }
    for (const k of prior.current) {
      const x = cur.get(k);
      const old = x?.card ?? last.current.get(k);
      const swap = old ? (swaps.get(old.id) ?? []) : [];
      if (old) swaps.delete(old.id);
      if (x) {
        gone.current.delete(k);
        slots.push({ key: k, ...x });
      } else if (!swap.length) {
        let g = gone.current.get(k);
        if (!g && old) {
          g = { text: all.some((c) => cardKey(c) === k) ? `${old.id} hidden by the filter` : `${old.id} resolved`, until: at + GONE_MS };
          gone.current.set(k, g);
        }
        if (g && g.until > at) slots.push({ key: k, gone: g.text });
      }
      for (const y of swap) slots.push({ key: cardKey(y.card), ...y });
    }
  }
  prior.current = slots.map((x) => x.key);
  for (const x of slots) if ("card" in x) last.current.set(x.key, x.card);
  const known = seenKeys.current;
  for (const x of slots) if ("card" in x && known && !known.has(x.key)) arriving.current.set(x.key, at + flashMs());
  if (board && tree) seenKeys.current = new Set([...(known ?? []), ...slots.map((x) => x.key)]);
  const wake = Math.min(...[...gone.current.values()].filter((g) => g.until > at).map((g) => g.until), ...arriving.current.values());
  useEffect(() => {
    if (wake === Infinity) return;
    const t = window.setTimeout(() => {
      const now = Date.now();
      for (const [k, until] of arriving.current) if (until <= now) arriving.current.delete(k);
      bump();
    }, Math.max(0, wake - Date.now()));
    return () => window.clearTimeout(t);
  }, [wake]);
  const urgent = held.filter(isFail).length;
  const heldWord = held.length ? `${held.length} new${urgent ? ` - ${urgent} ${urgent === 1 ? "blocker" : "blockers"}` : ""}` : "";
  const showHeld = () => {
    prior.current = null;
    land.current = true;
    edge.toTop();
    bump();
  };
  useLayoutEffect(() => {
    if (!land.current) return;
    land.current = false;
    const first = edge.el()?.querySelector<HTMLElement>("article.nc");
    if (first) focusStop(first);
  });
  const asks = useMemo(() => new Map(shown.map(({ card: c }) => [cardKey(c), parseAsk(c, true)])), [shown]);
  const bn = useMemo(() => {
    const b = cards && tree ? bottleneckOf(cards, fx, tree) : null;
    const host = b ? cards?.find((c) => c.id === b.cardId) : undefined;
    if (!b || !host || !tree) return null;
    const target: InspectTarget = refKey(fx.nodeOf(host, tree)?.id) === refKey(b.issueId) ? { kind: "card", key: b.cardId } : { kind: "issue", key: b.issueId };
    return { cardId: b.cardId, text: b.text, target };
  }, [cards, tree, fx]);
  const pane = useRef<HTMLDivElement>(null);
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
    const inspectItem = { id: "inspect", label: "Inspect", name: `Inspect card ${name}`, run: () => inspect({ kind: "card", key: card.id }, row) };
    if (waiting) return { label: `Actions for card ${name}`, items: [ctlItem(row, ".nc-undo", "Undo", "undo"), "sep", inspectItem] };
    const opts = [...row.querySelectorAll<HTMLElement>(".nc-opts button[data-opt]")].map((b) => ctlItem(row, `.nc-opts button[data-opt="${b.dataset.opt}"]`, undefined, `opt:${b.dataset.opt}`));
    const t = ticketOf(card, tree);
    const ask = asks.get(key);
    const review = ask?.link && safeUrl(ask.link.href) ? ask.link : null;
    const link = safeUrl(card.link);
    const thread = card.ticket;
    return {
      label: `Actions for card ${name}`,
      items: [
        ...opts,
        card.ticket && acts ? { id: "reply", label: "Reply…", name: `Reply in your own words to ${name}`, run: () => acts.reply() } : null,
        acts ? { id: "dismiss", label: "Dismiss", name: `Dismiss ${name}`, disabled: offline, run: () => acts.dismiss() } : null,
        "sep",
        inspectItem,
        thread && ticketGo && t && !t.done ? { id: "tickets", label: "Show in Tickets", name: `Show ${who} in Tickets, card ${card.id}`, run: () => ticketGo(thread, who, "issues") } : null,
        { id: "full", label: "Full message", name: `Full message for ${name}`, run: () => openFull(card, row) },
        review ? { id: "review", label: review.text, name: `${review.text} for ${name}`, href: review.href } : null,
        link ? { id: "thread", label: "Open thread", name: `Open thread ${card.worker?.label ?? card.label ?? ""} for ${card.id}`, href: link, thread: true } : null,
      ],
    };
  };
  const [menuOn, menu] = useRowMenu("article.nc", build);

  const trackFocus = (e: FocusEvent<HTMLDivElement>) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-key]");
    const key = el?.dataset.key;
    if (key) focused.current = { key, at: sorted.findIndex((c) => cardKey(c) === key) };
  };

  useLayoutEffect(() => {
    const was = focused.current;
    if (!was || sorted.some((c) => cardKey(c) === was.key)) return;
    focused.current = null;
    const active = document.activeElement;
    if (active && active !== document.body) return;
    const items = pane.current?.querySelectorAll<HTMLElement>("article.nc");
    const next = items?.[Math.min(Math.max(was.at, 0), items.length - 1)] ?? pane.current?.querySelector<HTMLElement>(".all-clear, .nc-none");
    next?.focus();
  });

  const dismissNotice = (btn: HTMLButtonElement, id: number) => {
    const note = btn.closest(".nc-alert");
    const near = [note?.nextElementSibling, note?.previousElementSibling].find((el) => el?.matches(".nc-alert"));
    const next = btn === document.activeElement ? (near?.querySelector<HTMLElement>("button") ?? pane.current?.querySelector<HTMLElement>(".nc, .nc-gone, .all-clear, .nc-none")) : null;
    store.dismissNotice(id);
    next?.focus();
  };

  const live = (
    <>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {heldWord ? (
        <button type="button" className="nc-new" data-urgent={urgent ? "" : undefined} aria-label={`Show ${heldWord} in Needs you`} onClick={showHeld}>
          {heldWord}
        </button>
      ) : null}
      {notices
        .filter((n) => n.tone === "fail")
        .map((n) => (
          <p key={n.id} className="nc-alert is-fail" role="alert">
            <Icon name="blocker" small />
            <span className="nc-alert-text">{n.text}</span>
            <IconButton icon="dismiss" small label="Dismiss this notice" className="nc-btn nc-quiet nc-ic" onClick={(e) => dismissNotice(e.currentTarget, n.id)} />
          </p>
        ))}
      <div className="nc-toast-dock">
        {notices
          .filter((n) => n.tone === "done")
          .map((n) => (
            <DoneToast key={n.id} notice={n} onDismiss={dismissNotice} />
          ))}
      </div>
    </>
  );

  if (!board || !tree) return <p className="pane-note">Loading the board.</p>;
  if (slots.length === 0) {
    return (
      <div ref={pane} className="nc-pane">
        {live}
        {all.length ? (
          <p className="pane-note nc-none" role="status" tabIndex={-1}>
            No cards match the filter.
          </p>
        ) : (
          <p className="all-clear" role="status" tabIndex={-1}>
            <Icon name="clear" small />
            <span className="all-clear-text">All clear. Nothing is waiting on you.</span>
          </p>
        )}
        {!all.length && filter.on ? <p className="pane-note nc-none">No cards match the filter.</p> : null}
      </div>
    );
  }
  return (
    <div ref={pane} className="nc-pane" onFocus={trackFocus}>
      {live}
      <ul ref={edge.ref} className="nc-list" aria-label="Needs you" {...menuOn} {...edge.props}>
        {slots.map((x) => {
          if ("gone" in x) {
            return (
              <li key={x.key} className="nc-item" data-key={x.key} data-gone="">
                <p className="nc-gone" tabIndex={-1} aria-label={x.gone}>
                  {x.gone}
                </p>
              </li>
            );
          }
          const { card, stale, key } = x;
          const inst = cardInstance(card);
          const send = sends.find((s) => s.id === card.id && s.inst === inst) ?? null;
          return (
            <li key={key} className="nc-item" data-key={key} data-stale={stale ? "" : undefined} data-arrive={(arriving.current.get(key) ?? 0) > at ? "" : undefined}>
              <NeedsTile
                card={card}
                ask={asks.get(key) ?? parseAsk(card, true)}
                send={send}
                title={ticketTitle(ticketOf(card, tree))}
                bottleneck={bn?.cardId === card.id ? bn : null}
                offline={offline}
                undoSecs={board.service.undoSecs || 5}
                now={now}
                announce={announce}
                openFull={openFull}
                acts={tileActs}
                stale={stale}
              />
            </li>
          );
        })}
      </ul>
      {menu}
    </div>
  );
}

export function useNeedsYouHold(): boolean {
  const { live, noted } = useDictSlots();
  return [live, ...noted].some((slot) => slot?.startsWith(REPLY_SLOT));
}

export function useNeedsYouSummary(): PaneSummary {
  const all = useBoard((s) => s.board?.cards);
  const refused = useBoard((s) => s.notices.filter((n) => n.tone === "fail").length);
  const filter = useBoardFilter();
  return useMemo(() => {
    if (!all) return { count: null, text: "Loading", urgency: null };
    const cards = all.filter(filter.card);
    const count = filter.count(cards.length, all.length);
    if (refused > 0) return { count, text: `${refused} to check`, urgency: "blocker" };
    const blockers = cards.filter(isFail).length;
    if (blockers > 0) return { count, text: blockers === 1 ? "1 blocker" : `${blockers} blockers`, urgency: "blocker" };
    if (cards.length > 0) return { count, text: "Waiting", urgency: "gate" };
    if (all.length > 0) return { count, text: "None match", urgency: null };
    return { count, text: "All clear", urgency: "clear" };
  }, [all, filter, refused]);
}
