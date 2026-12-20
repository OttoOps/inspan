import { Component, createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type MutableRefObject, type ReactNode } from "react";
import { useTriageFocus } from "../layout/triageFocus";
import { cardInstance, cardKey, type CardMessage } from "../api/board";
import { isApiError } from "../api/errors";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { ExceptionDecision } from "./ExceptionDecision";
import { Icon, type IconName } from "../layout/icons";
import { useBoard, useBoardStore } from "../store/react";
import { answerable, cardName, cardOptions, cutAt, optNo, sameCause, cardWord, escalationFacts, escalationHead, opensThread, parseAsk, safeUrl, ticketOf, ticketTitle, tileKey, toneOf, untok, type Ask, type Tone } from "./needs";
import { askAt, askCovered, gateBody, gateParts, linkName, mdBlocks, mdPlain, mdTableRows, mdTooBig, optWhy, splitLabel } from "./markdown";
import { Lines, Markdown } from "./Markdown";
import { useInspector } from "./inspect";
import { CardGo, RefLeave, RefText, RefTime } from "./RefChip";
import { CauseLine, ThreadLink, tileText, type TileText } from "./NeedsYou";
import { SplitSummary } from "./SplitSummary";
import { AGE_TICK_MS, useNow } from "./hooks";
import "./needs.css";

export type OpenFull = (key: string, from: HTMLElement | null) => void;

const FullContext = createContext<OpenFull>(() => {});

export function useOpenFull(): OpenFull {
  return useContext(FullContext);
}

export function canShowModal(): boolean {
  return typeof HTMLDialogElement !== "undefined" && typeof HTMLDialogElement.prototype.showModal === "function";
}

const TONE_ICON: Record<Tone, IconName> = { gate: "gate", fail: "blocker", report: "report" };

const askNorm = (t: string) => untok(t).trim().replace(/[.!?]+$/, "").toLowerCase();

const loose = (t: string) =>
  untok(t)
    .toLowerCase()
    .replace(/\.\.\.$|…$/, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();

function within(part: string, whole: string): boolean {
  const p = loose(part);
  if (!p) return false;
  return whole.split("\n").some((l) => loose(l) === p) || (p.length >= 24 && loose(whole).includes(p));
}

function kept(t: string): string[] {
  const table = mdTableRows(t);
  return t
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((l) => l.trimEnd())
    .filter((l, i) => l.trim() && !table[i]);
}

function repeats(said: string, body: string): boolean {
  if (mdTooBig(said) || mdTooBig(body)) return false;
  const known = kept(body);
  const parts = kept(said);
  if (parts.map((l) => l.trim()).join(" ").length < 40) return false;
  return known.some((_, i) => parts.every((l, j) => known[i + j] === l));
}

const STOP = new Set(["about", "after", "again", "before", "being", "could", "every", "first", "other", "should", "since", "still", "their", "there", "these", "thing", "those", "through", "under", "until", "where", "which", "while", "would"]);

function words(t: string): Set<string> {
  return new Set(loose(t).split(" ").filter((w) => /^\p{L}{5,}$/u.test(w) && !STOP.has(w)));
}

function elsewhere(said: string, body: string, cardText: string): boolean {
  const w = words(said);
  if (w.size < 3) return false;
  const known = words(body + " " + cardText);
  const shared = [...w].filter((x) => known.has(x)).length;
  return shared / w.size < 0.34;
}

function errorText(e: unknown): string {
  return isApiError(e) || e instanceof Error ? e.message : String(e);
}

function KindPill({ card, tone }: { card: PlacedCard; tone: Tone }) {
  return (
    <span className={`nc-kw is-${tone}`}>
      <Icon name={TONE_ICON[tone]} small />
      {cardWord(card)}
    </span>
  );
}

type Loaded = { state: "loading" } | { state: "ok"; text: string; from?: string | null } | { state: "error"; text: string };
type ThreadContext = { state: "loading" } | { state: "ok"; text: string; thread: string | null; handle?: string | null } | { state: "error"; text: string } | { state: "remote" };

function FullMessage({
  card,
  ask,
  tile,
  blocked,
  onClose,
  onLeave,
  onAnswer,
}: {
  card: PlacedCard;
  ask: Ask;
  tile: TileText;
  blocked: "offline" | "sending" | null;
  onClose: () => void;
  onLeave: () => void;
  onAnswer: (n: number, option: string) => void;
}) {
  const store = useBoardStore();
  const causes = useBoard((s) => s.board?.causes);
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const hid = useId();
  const [msg, setMsg] = useState<Loaded>({ state: "loading" });
  const [thread, setThread] = useState<ThreadContext>({ state: "loading" });
  const now = useNow(AGE_TICK_MS);
  const close = useRef(onClose);
  close.current = onClose;
  const leave = useRef(onLeave);
  leave.current = onLeave;

  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (!d.open) {
      if (typeof d.showModal === "function") d.showModal();
      else {
        d.dataset.fallback = "";
        d.setAttribute("open", "");
      }
    }
    heading.current?.focus();
    return () => {
      if (d.open && typeof d.close === "function") d.close();
    };
  }, []);

  const hasPlan = !!card.plan;
  useEffect(() => {
    if (!card.handle) return;
    let live = true;
    const body = (m: CardMessage) => {
      const plan = hasPlan ? (m.planText ?? "") : "";
      const at = plan ? m.body.lastIndexOf(plan) : -1;
      return at < 0 ? m.body : m.body.slice(0, at) + m.body.slice(at + plan.length);
    };
    store.readMessage(card.handle).then(
      (m) => live && setMsg(typeof m?.body === "string" ? { state: "ok", text: body(m), from: typeof m.from === "string" ? m.from : null } : { state: "error", text: "no message body" }),
      (e: unknown) => live && setMsg({ state: "error", text: errorText(e) }),
    );
    return () => {
      live = false;
    };
  }, [store, card.handle, hasPlan]);

  useEffect(() => {
    if (card.exception) return;
    let live = true;
    store.readCardContext(card.id).then(
      (m) =>
        live &&
        setThread(m === null ? { state: "remote" } : { state: "ok", text: typeof m.message === "string" ? m.message : "", thread: m.thread ?? null, handle: m.handle }),
      (e: unknown) => live && setThread({ state: "error", text: errorText(e) }),
    );
    return () => {
      live = false;
    };
  }, [store, card.id, card.at, card.token, card.exception]);

  const target = card.worker?.thread ?? card.ticket;
  const matchesCard = thread.state === "ok" && (thread.handle ?? null) === card.handle && thread.thread === target;
  const matchesSender = thread.state === "ok" && (thread.handle === undefined || thread.handle === card.handle) &&
    msg.state === "ok" && !!msg.from && thread.thread === msg.from;
  const expiredReport = card.kind === "report" && msg.state === "error";
  const vouched = matchesSender || (matchesCard && (!card.handle || msg.state === "ok" || expiredReport));
  const unverified = !!card.handle && msg.state === "error" && !vouched;
  const moved = thread.state === "ok" && !unverified && !vouched && !(card.handle && msg.state === "loading");
  const said0 = vouched ? thread.text.trim() : "";
  const same = said0 !== "" && msg.state === "ok" && said0 === untok(msg.text).trim();
  const echo = !same && said0 !== "" && msg.state === "ok" && repeats(said0, msg.text);
  const apart = said0 !== "" && !same && !echo && msg.state === "ok" && elsewhere(said0, msg.text, card.text);
  const note =
    thread.state === "loading" || (card.handle && msg.state === "loading")
      ? "Loading the thread's last message."
      : unverified && thread.state === "ok"
        ? "The thread's last message is not shown because the full message did not load."
      : moved
        ? "This card has changed since it was shown. Reopen it for the thread's last message."
      : thread.state === "remote"
        ? "The thread's last message shows only on this machine's board."
        : thread.state === "error"
          ? `The thread's last message did not load: ${thread.text}`
          : !said0
            ? "The thread has no message to show."
            : same
              ? "The thread's last message is the message above."
              : echo
                ? "The thread's last message repeats the message above."
                : "";
  const link = safeUrl(card.link);
  const tone = toneOf(card);
  const group = sameCause(card, causes);
  const named = splitLabel(card.label);
  const options = answerable(card) ? cardOptions(card) : [];
  const esc = card.escalation ?? null;
  const ok = !!card.handle && msg.state === "ok";
  const raw = ok && mdTooBig(msg.text);
  const found = ok && !esc ? askAt(msg.text) : null;
  const sought = found && (found.how === "action" || tone !== "report") ? found : null;
  const shown = ok ? gateBody(msg.text, sought) : "";
  const led = !!card.ask && sought?.how === "action" && sought.i === 0;
  const parts = ok && !raw ? gateParts(options, shown, !led) : { ask: null, why: [], subs: [], blocks: [] };
  const act = sought?.text ?? card.text;
  const full = ok ? parseAsk({ text: act, label: card.label, prUrl: sought ? null : card.prUrl, repo: card.repo }, true, false) : ask;
  const said = optWhy(act, options);
  const why = options.map((_, i) => parts.why[i] ?? said[i] ?? null);
  const rows = !led && options.length >= 2 && options.every((_, i) => !parts.why[i] && !parts.subs[i]?.length && said[i]) && askCovered(untok(act), options);
  const fullLink = (full.link && !cutAt(act, full.link.href) ? full.link : null) ?? ask.link ?? full.link;
  const here = fullLink && safeUrl(fullLink.href) ? fullLink : null;
  const shownAsk = parts.ask ? askNorm(parts.ask.map(mdPlain).join(" ")) : rows ? "" : askNorm(full.ask || "");
  const tileSaid = tile.said && !shownAsk.includes(askNorm(tile.said)) && !(ok && within(card.text, shown)) ? tile.said : "";
  const ref = named?.ref ?? (tile.heading && tileKey(card.label) ? card.label : null);

  return (
    <RefTime at={card.at}>
    <RefLeave.Provider value={() => leave.current()}>
    <dialog
      ref={dialog}
      className="nc-dlg"
      data-exception={card.exception ? "" : undefined}
      aria-labelledby={hid}
      onCancel={(e) => {
        e.preventDefault();
        close.current();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        close.current();
      }}
      onClick={(e) => {
        if (e.target === dialog.current) close.current();
      }}
    >
      <div className="nc-dlg-top">
        {!card.exception ? <p className="nc-dlg-kind">
          <Icon name="message" small />
          Full message
        </p> : null}
        {ref ? <span className="badge nc-dlg-ref">{ref}</span> : null}
        <h2 id={hid} ref={heading} tabIndex={-1} aria-label={ref ? `${ref} ${untok(tile.heading)}` : undefined}>
          {card.exception?.scope.kind === "githubPush" ? "Review GitHub push" : tile.heading ? <RefText text={tile.heading} /> : (card.label ?? `Card ${card.id}`)}
        </h2>
        {!card.exception ? <KindPill card={card} tone={toneOf(card)} /> : null}
        <button type="button" className="nc-btn nc-quiet nc-dlg-close" onClick={() => close.current()}>
          Close
        </button>
      </div>
      <div className="nc-dlg-body">
        {card.exception ? (
          <ExceptionDecision key={card.exception.request} card={card} request={card.exception} blocked={blocked !== null} now={now} />
        ) : (
        <section className={`nc-decide k-${tone}`} aria-label={tone === "report" ? "Reported" : "Your call"}>
          <h3>{tone === "report" ? "Reported" : "Your call"}</h3>
          {esc ? (
            <>
              <p className="nc-dlg-ask">
                <RefText text={escalationHead(card)} />
              </p>
              <ul className="nc-dlg-esc" aria-label="What happened">
                {escalationFacts(esc, now).map((f) => (
                  <li key={f}>{f}</li>
                ))}
              </ul>
            </>
          ) : parts.ask ? (
            <p className="nc-dlg-ask">
              <Lines lines={parts.ask} />
            </p>
          ) : rows ? null : (
            <p className="nc-dlg-ask">{full.ask ? <RefText text={full.ask} /> : card.id}</p>
          )}
          {tileSaid && !esc ? (
            <p className="nc-dlg-meta nc-dlg-tile">
              On the card: <RefText text={tileSaid} />
            </p>
          ) : null}
          {options.length ? (
            <div className="nc-dlg-opts" role="group" aria-label="Answers">
              {options.map((o, i) => {
                const w = why[i];
                return (
                  <div className="nc-dlg-opt" key={o}>
                    {opensThread(card, o) && link ? (
                      <ThreadLink href={link} label={`${o}, ${cardName(card)}`} className="nc-btn nc-answer">
                        {o}
                      </ThreadLink>
                    ) : (
                    <button
                      type="button"
                      className="nc-btn nc-answer"
                      aria-label={`${o}, reply to ${cardName(card)}`}
                      aria-disabled={blocked ? "true" : undefined}
                      onClick={() => {
                        if (!blocked) onAnswer(optNo(card, o), o);
                      }}
                    >
                      {o}
                    </button>
                    )}
                    {w || parts.subs[i]?.length ? (
                      <div className="nc-dlg-why">
                        {w ? typeof w === "string" ? <RefText text={w} /> : <Lines lines={w} /> : null}
                        {parts.subs[i]?.length ? <Markdown blocks={parts.subs[i] ?? []} kv className="md nc-md" /> : null}
                      </div>
                    ) : null}
                  </div>
                );
              })}
            </div>
          ) : null}
          {options.length && blocked ? (
            <p className="nc-dlg-meta" role="status">
              {blocked === "offline" ? "The board is offline. Answers wait until it reconnects." : "A reply to this card is already being sent."}
            </p>
          ) : null}
          {card.loosePr?.branch ? (
            <p className="nc-dlg-meta">
              Branch: <code>{card.loosePr.branch}</code>
              {card.loosePr.baseBranch ? (
                <>
                  {" -> "}
                  <code>{card.loosePr.baseBranch}</code>
                </>
              ) : null}
            </p>
          ) : null}
          {!options.length && card.loosePr?.reason ? (
            <p className="nc-dlg-meta">{card.loosePr.reason}</p>
          ) : null}
          {!ok && !esc && full.detail ? <p className="nc-dlg-meta">
              <RefText text={full.detail} />
            </p> : null}
          {here ? (
            <p className="nc-dlg-here">
              <ThreadLink href={here.href} label={linkName(here.href, here.text)}>
                {"↗ " + linkName(here.href, here.text)}
              </ThreadLink>
            </p>
          ) : null}
        </section>
        )}
        {group ? (
          <section aria-label="Same cause">
            <h3>Same cause</h3>
            <CauseLine group={group} />
            <p className="nc-dlg-meta">Each card is answered on its own, so each thread gets only its own answer.</p>
          </section>
        ) : null}
        {card.plan ? (
          <section aria-label="Split plan">
            <h3>Split plan</h3>
            <SplitSummary plan={card.plan} />
          </section>
        ) : null}
        {card.handle && !(ok && !raw && parts.blocks.length === 0) ? (
          <section>
            <h3>Details</h3>
            {raw ? (
              <pre className="nc-raw">{untok(led ? shown : msg.text)}</pre>
            ) : ok ? (
              <Markdown blocks={parts.blocks} kv className="md nc-md" />
            ) : (
              <p className="nc-dlg-meta" data-state={msg.state}>
                {msg.state === "loading" ? "Loading..." : untok(msg.text)}
              </p>
            )}
          </section>
        ) : null}
        {!card.exception ? <section>
          <h3>Thread&apos;s last message</h3>
          {apart ? <p className="nc-dlg-meta nc-dlg-apart">About something else: the thread moved on after this card.</p> : null}
          {said0 && !same && !echo ? (
            mdTooBig(said0) ? (
              <pre className="nc-raw nc-quote">{said0}</pre>
            ) : (
              <Markdown blocks={mdBlocks(said0)} kv className="md nc-md nc-quote" />
            )
          ) : null}
          {note ? <p className="nc-dlg-meta">{note}</p> : null}
        </section> : null}
      </div>
      {link && !options.some((o) => opensThread(card, o)) ? (
        <p className="nc-dlg-link">
          <ThreadLink href={link} label={`Open the thread for ${cardName(card)}`}>
            {card.worker ? `Open ${card.worker.label}` : "Open the thread"}
          </ThreadLink>
        </p>
      ) : null}
    </dialog>
    </RefLeave.Provider>
    </RefTime>
  );
}

interface Want {
  key: string;
  from: HTMLElement | null;
  gen: number;
}

type After = { kind: "back"; id: string; from: HTMLElement | null } | { kind: "answer"; id: string; key: string; n: number; option: string; from: HTMLElement | null };

const usable = (el: HTMLElement | null): el is HTMLElement => !!el?.isConnected && !el.closest("[hidden]");

function press(tile: HTMLElement, key: string, n: number, option: string): boolean {
  if (tile.closest<HTMLElement>(".nc-item")?.dataset.key !== key) return false;
  const btn = tile.querySelector<HTMLButtonElement>(`button[data-opt="${n}"]`);
  if (!btn || btn.dataset.answer !== option) return false;
  btn.focus();
  btn.click();
  return true;
}

class FullGuard extends Component<{ onFail: () => void; children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError(): { failed: boolean } {
    return { failed: true };
  }

  override componentDidCatch(): void {
    this.props.onFail();
  }

  override render(): ReactNode {
    return this.state.failed ? null : this.props.children;
  }
}

export function FullProvider({ children, backRef }: { children: ReactNode; backRef?: MutableRefObject<() => boolean> }) {
  const cards = useBoard((s) => s.board?.cards);
  const tree = useBoard((s) => s.board?.tree);
  const sends = useBoard((s) => s.sends);
  const offline = useBoard((s) => s.connection !== "live");
  const auth = useBoard((s) => s.auth);
  const cardGo = useContext(CardGo);
  const { close: closeInspector } = useInspector();
  const focus = useTriageFocus();
  const [want, setWant] = useState<Want | null>(null);
  const gen = useRef(0);
  const after = useRef<After | null>(null);
  const card = want && !auth ? (cards?.find((c) => cardKey(c) === want.key) ?? null) : null;

  useEffect(() => {
    if (want && !card) setWant(null);
  }, [want, card]);

  const open = useCallback<OpenFull>((key, from) => {
    after.current = null;
    setWant({ key, from, gen: ++gen.current });
  }, []);

  const shut = () => {
    if (want && card) after.current = { kind: "back", id: card.id, from: want.from };
    setWant(null);
  };

  const leave = () => {
    after.current = null;
    setWant(null);
  };

  useLayoutEffect(() => {
    if (!backRef) return;
    backRef.current = () => {
      if (!want || !card) return false;
      shut();
      return true;
    };
  });

  const answer = (n: number, option: string) => {
    if (!want || !card) return;
    after.current = { kind: "answer", id: card.id, key: want.key, n, option, from: want.from };
    setWant(null);
    if (!focus.on) closeInspector(false);
  };

  useLayoutEffect(() => {
    const a = after.current;
    if (!a || want) return;
    after.current = null;
    if (a.kind === "back") {
      if (usable(a.from)) a.from.focus();
      else cardGo?.(a.id);
      return;
    }
    if (cardGo) return cardGo(a.id, (tile) => void press(tile, a.key, a.n, a.option));
    const item = [...document.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.dataset.key === a.key);
    const tile = item?.querySelector<HTMLElement>("article.nc:not([data-stale])");
    if (!(tile && press(tile, a.key, a.n, a.option)) && usable(a.from)) a.from.focus();
  });

  const ask = card ? parseAsk(card, true) : null;
  const blocked = !card ? null : offline ? "offline" : sends.some((x) => x.id === card.id && x.inst === cardInstance(card) && x.phase !== "failed") ? "sending" : null;
  return (
    <FullContext.Provider value={open}>
      {children}
      {want && card && ask ? (
        <FullGuard key={want.gen} onFail={shut}>
          <FullMessage card={card} ask={ask} tile={tileText(card, ask, tree ? ticketTitle(ticketOf(card, tree)) : "")} blocked={blocked} onClose={shut} onLeave={leave} onAnswer={answer} />
        </FullGuard>
      ) : null}
    </FullContext.Provider>
  );
}
