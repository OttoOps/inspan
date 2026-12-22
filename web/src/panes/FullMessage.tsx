import {
  Component,
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MutableRefObject,
  type ReactNode,
} from "react";
import { useTriageFocus } from "../layout/triageFocus";
import { cardInstance, cardKey, type CardMessage } from "../api/board";
import { isApiError } from "../api/errors";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { Icon } from "../layout/icons";
import { useBoard, useBoardStore } from "../store/react";
import type { DraftMode } from "../store/store";
import { BehindLine, Checks, FateGlyph, VerdictMark } from "./Decision";
import { behindOf, factsOf, fateOf } from "./decisionFacts";
import { ExceptionDecision } from "./ExceptionDecision";
import { AGE_TICK_MS, useNow } from "./hooks";
import { useInspector } from "./inspect";
import { askAt, askCovered, gateBody, gateParts, linkName, mdBlocks, mdPlain, mdTableRows, mdTooBig, optWhy, splitLabel } from "./markdown";
import { Lines, Markdown } from "./Markdown";
import {
  age,
  answerable,
  cardName,
  cardOptions,
  choiceMeanings,
  cutAt,
  decisionNote,
  decisionOf,
  escalationFacts,
  escalationHead,
  FlowIndex,
  isFail,
  opensThread,
  optNo,
  parseAsk,
  replyable,
  reviewChoices,
  safeUrl,
  sameCause,
  ticketOf,
  ticketTitle,
  tileKey,
  tilePr,
  toneOf,
  untok,
  type Ask,
} from "./needs";
import { CauseLine, ThreadLink, tileText, type TileText } from "./NeedsYou";
import { CardGo, DISCUSS_EVENT, REPLY_EVENT, RefLeave, RefText, RefTime } from "./RefChip";
import { SplitSummary } from "./SplitSummary";
import "./needs.css";
import "./fullMessage.css";

export type OpenFull = (key: string, from: HTMLElement | null) => void;

const FullContext = createContext<OpenFull>(() => {});

export function useOpenFull(): OpenFull {
  return useContext(FullContext);
}

export function canShowModal(): boolean {
  return typeof HTMLDialogElement !== "undefined" && typeof HTMLDialogElement.prototype.showModal === "function";
}

const askNorm = (t: string) => untok(t).trim().replace(/[.!?]+$/, "").toLowerCase();

const MERGE_ASK = /^merge (?:(?:PR|MR|pull request|merge request) )?(?:\[\[(?:pr|mr):(?=[^\]\s]+\]\]))?([\w./-]*)([#!]\d+)(?:(?<=\[\[(?:pr|mr):[^\]\s]*)\]\])?(?: on GitLab)?(?: at (?:head )?([0-9a-f]{7,40}))?(?:: reply ((?:["“][^"”]+["”](?:,? or |, )?)+))?(?:[.?](?=\s|$)|$)\s*(.*)$/is;

function namesTarget(repo: string, number: string, target: string): boolean {
  const [, home = "", n] = /^\S+ (\S*?)([#!]\d+)/.exec(target) ?? [];
  const [said, known] = [repo.toLowerCase(), home.toLowerCase()];
  return n === number && (!said || said === known || known.endsWith(`/${said}`));
}

const escaped = (t: string) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const cleanWhy = (s: string) => s.replace(/\s*[-\u2013\u2014]\s*$/, "").trim();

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

const STOP = new Set([
  "about",
  "after",
  "again",
  "before",
  "being",
  "could",
  "every",
  "first",
  "other",
  "should",
  "since",
  "still",
  "their",
  "there",
  "these",
  "thing",
  "those",
  "through",
  "under",
  "until",
  "where",
  "which",
  "while",
  "would",
]);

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

const discussable = (card: PlacedCard) => !!card.ticket && !card.flow && !card.moveOffer;
const isDropTicket = (card: PlacedCard, opt: string, askText: string) =>
  isFail(card) && opt === "drop" && /^Retry,? or drop the ticket\?$/i.test(askText);

type Loaded = { state: "loading" } | { state: "ok"; text: string; from?: string | null } | { state: "error"; text: string };
type ThreadContext =
  | { state: "loading" }
  | { state: "ok"; text: string; thread: string | null; handle?: string | null }
  | { state: "error"; text: string }
  | { state: "remote" };

function FullMessage({
  card,
  ask,
  tile,
  blocked,
  onClose,
  onLeave,
  onAnswer,
  onWrite,
}: {
  card: PlacedCard;
  ask: Ask;
  tile: TileText;
  blocked: "offline" | "sending" | null;
  onClose: () => void;
  onLeave: () => void;
  onAnswer: (n: number, option: string) => void;
  onWrite: (mode: DraftMode) => void;
}) {
  const store = useBoardStore();
  const key = cardKey(card);
  const causes = useBoard((s) => s.board?.causes);
  const tree = useBoard((s) => s.board?.tree);
  const flowData = useBoard((s) => s.flow.data);
  const flowOn = useBoard((s) => !!s.flow.data?.enabled);
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const hid = useId();
  const [msg, setMsg] = useState<Loaded>({ state: "loading" });
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [thread, setThread] = useState<ThreadContext>({ state: "loading" });
  const now = useNow(AGE_TICK_MS);
  const close = useRef(onClose);
  close.current = onClose;
  const leave = useRef(onLeave);
  leave.current = onLeave;

  const canReply = replyable(card);
  const canDiscuss = discussable(card);
  const draft = store.draft(key);
  const name = cardName(card);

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
    setMsg({ state: "loading" });
    const body = (m: CardMessage) => {
      const plan = hasPlan ? (m.planText ?? "") : "";
      const at = plan ? m.body.lastIndexOf(plan) : -1;
      return at < 0 ? m.body : m.body.slice(0, at) + m.body.slice(at + plan.length);
    };
    store.readMessage(card.handle).then(
      (m) =>
        live &&
        setMsg(
          typeof m?.body === "string"
            ? { state: "ok", text: body(m), from: typeof m.from === "string" ? m.from : null }
            : { state: "error", text: "no message body" },
        ),
      (e: unknown) => live && setMsg({ state: "error", text: errorText(e) }),
    );
    return () => {
      live = false;
    };
  }, [store, card.handle, hasPlan, loadAttempt]);

  useEffect(() => {
    if (card.exception) return;
    let live = true;
    store.readCardContext(card.id).then(
      (m) =>
        live &&
        setThread(
          m === null
            ? { state: "remote" }
            : { state: "ok", text: typeof m.message === "string" ? m.message : "", thread: m.thread ?? null, handle: m.handle },
        ),
      (e: unknown) => live && setThread({ state: "error", text: errorText(e) }),
    );
    return () => {
      live = false;
    };
  }, [store, card.id, card.at, card.token, card.exception]);

  const target = card.worker?.thread ?? card.ticket;
  const matchesCard = thread.state === "ok" && (thread.handle ?? null) === card.handle && thread.thread === target;
  const matchesSender =
    thread.state === "ok" &&
    (thread.handle === undefined || thread.handle === card.handle) &&
    msg.state === "ok" &&
    !!msg.from &&
    thread.thread === msg.from;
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

  const threadQuiet =
    !apart &&
    !(said0 && !same && !echo) &&
    (thread.state === "remote" || thread.state === "loading" || !said0 || same || echo);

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
  const full = sought ? parseAsk({ text: act, label: card.label, prUrl: null, repo: card.repo }, true, false) : ask;

  const fx = useMemo(() => new FlowIndex(flowOn ? flowData : null), [flowData, flowOn]);
  const pill = useMemo(() => tilePr(card), [card]);
  const decision = useMemo(() => decisionOf(card, pill, tree ?? []), [card, pill, tree]);
  const facts = useMemo(() => factsOf(card, decision.url, tree ?? []), [card, decision.url, tree]);
  const behind = useMemo(() => behindOf(card, fx, tree ?? []), [card, fx, tree]);

  const review = useMemo(() => reviewChoices(card, decision.target), [card, decision.target]);
  const rawContext = decision.target ? decisionNote(card, full, decision.target, full.detail) : full.detail;
  const pair = useMemo(
    () => (!esc && !card.exception && !card.loosePr ? choiceMeanings(card, rawContext, decision.target) : null),
    [esc, card, rawContext, decision.target],
  );

  const said = useMemo(() => optWhy(act, options), [act, options]);
  const why = options.map((_, i) => {
    const p = parts.why[i];
    if (p) return p;
    if (pair?.meanings[i]) return pair.meanings[i];
    const s = said[i];
    if (s) return cleanWhy(s);
    if (review?.meanings[i]) return review.meanings[i];
    return null;
  });

  const rows =
    !led &&
    options.length >= 2 &&
    options.every((_, i) => !parts.why[i] && !parts.subs[i]?.length && (said[i] || pair?.meanings[i])) &&
    askCovered(untok(act), options);

  const fullLink = (full.link && !cutAt(act, full.link.href) ? full.link : null) ?? ask.link ?? full.link;
  const here = fullLink && safeUrl(fullLink.href) ? fullLink : null;
  const shownAsk = parts.ask ? askNorm(parts.ask.map(mdPlain).join(" ")) : rows ? "" : askNorm(full.ask || "");
  const tileSaid = tile.said && !shownAsk.includes(askNorm(tile.said)) && !(ok && within(card.text, shown)) ? tile.said : "";
  const ref = named?.ref ?? (tile.heading && tileKey(card.label) ? card.label : null);

  const fates = options.map((o) => fateOf(card, o));
  const forked = new Set(fates).size > 1;
  const headAskText = parts.ask ? parts.ask.map(mdPlain).join(" ") : full.ask || "";
  const mergeAsk = !parts.ask && !esc && decision.sure && decision.change && decision.target && /^Merge\s+/i.test(decision.pre) ? MERGE_ASK.exec(full.ask) : null;
  const merge = mergeAsk && namesTarget(mergeAsk[1]!, mergeAsk[2]!, decision.target!) && [...(mergeAsk[4] ?? "").matchAll(/["“]([^"”]+)["”]/g)].every((m) => options.includes(m[1]!)) ? mergeAsk : null;
  const headSha = merge?.[3]?.slice(0, 7);
  const shownFact = (t: string) => /^checks are green\.?$/i.test(t) && facts.checks.some((x) => x.word === "Checks pass");
  const mergeRest = merge?.[5] && !shownFact(merge[5]) ? merge[5] : "";
  const ageText = age(card.at, now) || card.atLocal;
  const writer = card.worker && card.worker.label !== ref ? card.worker.label : "";

  const unsaid = () => {
    if (sought || esc || (ok && within(card.text, shown))) return "";
    let t = (pair ? pair.note : rawContext).replace(/\s+/g, " ").trim();
    for (const [i, w] of why.entries()) {
      if (typeof w === "string") t = t.replace(new RegExp(`(?:^|\\s)- ["“]${escaped(options[i]!)}["”]: ${escaped(w)}(?=\\s|$)`, "i"), "").trim();
    }
    return askNorm(t) === askNorm(headAskText) || shownFact(t) ? "" : t;
  };
  const cleanedDetail = unsaid();

  const hasDetails = !!card.handle && !(ok && !raw && parts.blocks.length === 0);
  const bare =
    !card.exception &&
    !card.plan &&
    !group &&
    (!card.handle || (ok && !raw && parts.blocks.length === 0)) &&
    threadQuiet &&
    (!said0 || same || echo);
  const nothingMore = bare && thread.state !== "loading";

  const isSplit = !card.exception && hasDetails && msg.state !== "error" && !bare;
  const showTools = !card.exception && (canReply || canDiscuss || (!!link && !options.some((o) => opensThread(card, o))));
  const verdictTone = isFail(card) ? "fail" : tone === "report" ? "report" : "need";
  const displayHeadline =
    card.exception?.scope.kind === "githubPush"
      ? "Review GitHub push"
      : tile.heading
        ? <RefText text={tile.heading} />
        : (card.label ?? `Card ${card.id}`);

  return (
    <RefTime at={card.at}>
      <RefLeave.Provider value={() => leave.current()}>
        <dialog
          ref={dialog}
          className="nc-dlg fm-dlg"
          data-exception={card.exception ? "" : undefined}
          data-compact={bare ? "" : undefined}
          data-split={isSplit ? "" : undefined}
          data-tone={verdictTone}
          data-ready={facts.verdict.ready ? "" : undefined}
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
          <header className="fm-top">
            <div className="fm-top-main">
              {!card.exception ? (
                <p className="fm-byline">
                  <span className="nc-dlg-kind fm-kind">
                    <Icon name="message" small />
                    Full message
                  </span>
                  <VerdictMark verdict={facts.verdict} />
                  {ref ? <span className="badge fm-ref">{ref}</span> : null}
                  {writer ? <span className="fm-who">{writer}</span> : null}
                  {ageText ? (
                    <time className="fm-when num" dateTime={card.at} title={card.atLocal || undefined}>
                      {ageText}
                    </time>
                  ) : null}
                </p>
              ) : ref ? (
                <p className="fm-byline">
                  <span className="badge fm-ref">{ref}</span>
                </p>
              ) : null}
              <h2 id={hid} ref={heading} tabIndex={-1} aria-label={ref ? `${ref} ${untok(tile.heading)}` : undefined}>
                {displayHeadline}
              </h2>
            </div>
            <button type="button" className="nc-btn nc-quiet fm-close" onClick={() => close.current()}>
              Close
            </button>
          </header>

          <div className="fm-layout">
            <div className="fm-reader">
              {group ? (
                <section className="fm-sec" aria-label="Same cause">
                  <h3>Same cause</h3>
                  <CauseLine group={group} />
                  <p className="fm-note">Each card is answered on its own, so each thread gets only its own answer.</p>
                </section>
              ) : null}

              {card.plan ? (
                <section className="fm-sec" aria-label="Split plan">
                  <h3>Split plan</h3>
                  <SplitSummary plan={card.plan} />
                </section>
              ) : null}

              {hasDetails ? (
                <section className={msg.state === "error" ? "fm-sec fm-sec-quiet" : "fm-sec fm-sec-hero"} data-state={msg.state}>
                  <h3>The message</h3>
                  {raw ? (
                    <pre className="nc-raw fm-raw">{untok(led ? shown : msg.text)}</pre>
                  ) : ok ? (
                    <Markdown blocks={parts.blocks} kv className="md nc-md fm-md" />
                  ) : msg.state === "loading" ? (
                    <p className="fm-status" data-state="loading">
                      Loading message…
                    </p>
                  ) : (
                    <div className="fm-error-line" data-state="error">
                      <Icon name="warning" small />
                      <span className="fm-err-copy">
                        Message unavailable: <span className="fm-err-reason">{untok(msg.text)}</span>
                      </span>
                      {card.handle ? (
                        <button
                          type="button"
                          className="nc-btn nc-quiet fm-retry"
                          onClick={() => {
                            heading.current?.focus();
                            setLoadAttempt((n) => n + 1);
                          }}
                        >
                          Retry
                        </button>
                      ) : null}
                    </div>
                  )}
                </section>
              ) : nothingMore ? (
                <p className="fm-nothing">Nothing more to read beyond the card.</p>
              ) : null}

              {!card.exception ? (
                <section className={threadQuiet ? "fm-sec fm-sec-inline" : "fm-sec fm-sec-thread"}>
                  <h3>Thread&apos;s last message</h3>
                  {apart ? <p className="fm-apart">About something else: the thread moved on after this card.</p> : null}
                  {said0 && !same && !echo ? (
                    mdTooBig(said0) ? (
                      <pre className="nc-raw nc-quote fm-quote">{said0}</pre>
                    ) : (
                      <Markdown blocks={mdBlocks(said0)} kv className="md nc-md nc-quote fm-quote fm-md" />
                    )
                  ) : null}
                  {note ? <p className={threadQuiet ? "fm-note-quiet" : "fm-note"}>{note}</p> : null}
                </section>
              ) : null}
            </div>

            {card.exception ? (
              <div className="fm-dock fm-dock-exc">
                <ExceptionDecision key={card.exception.request} card={card} request={card.exception} blocked={blocked !== null} now={now} />
              </div>
            ) : (
              <aside className="fm-dock" data-tone={verdictTone} data-ready={facts.verdict.ready ? "" : undefined}>
                <section className={`nc-decide fm-decide k-${tone}`} aria-label={tone === "report" ? "Reported" : "Your call"}>
                  <div className="fm-decide-head">
                    <h3>{tone === "report" ? "Reported" : "Your call"}</h3>
                    {decision.step ? <span className="fm-step num">{decision.step}</span> : null}
                  </div>
                  {facts.checks.length ? <Checks checks={facts.checks} /> : null}
                  {esc ? (
                    <>
                      <p className="nc-dlg-ask fm-ask">
                        <RefText text={escalationHead(card)} />
                      </p>
                      <ul className="nc-dlg-esc" aria-label="What happened">
                        {escalationFacts(esc, now).map((f) => (
                          <li key={f}>{f}</li>
                        ))}
                      </ul>
                    </>
                  ) : parts.ask ? (
                    <p className="nc-dlg-ask fm-ask">
                      <Lines lines={parts.ask} />
                    </p>
                  ) : rows ? null : merge ? (
                    <>
                      <p className="nc-dlg-ask fm-ask">
                        {decision.url ? (
                          <>
                            {decision.pre}
                            <a className="insp-dc-pr" href={decision.url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${decision.target}`}>
                              {decision.target}
                            </a>
                            {decision.post}
                          </>
                        ) : (
                          decision.text
                        )}
                        {headSha ? <span className="insp-dc-sha num">{`Head ${headSha}`}</span> : null}
                      </p>
                      {mergeRest ? (
                        <p className="fm-note">
                          <RefText text={mergeRest} />
                        </p>
                      ) : null}
                    </>
                  ) : (
                    <p className="nc-dlg-ask fm-ask">{full.ask ? <RefText text={full.ask} /> : card.id}</p>
                  )}
                  {tileSaid && !esc ? (
                    <p className="nc-dlg-meta nc-dlg-tile fm-tile">
                      On the card: <RefText text={tileSaid} />
                    </p>
                  ) : null}

                  {options.length ? (
                    <div className="nc-dlg-opts fm-opts" data-pair={options.length === 2 ? "" : undefined} role="group" aria-label="Answers">
                      {options.map((o, i) => {
                        const w = why[i];
                        const fate = fates[i];
                        const readyMain = fate === "main" && facts.verdict.ready;
                        const dropWord = isDropTicket(card, o, headAskText);
                        return (
                          <div className="nc-dlg-opt fm-opt" data-fate={fate} data-case={readyMain ? "ready" : undefined} key={o}>
                            {opensThread(card, o) && link ? (
                              <ThreadLink href={link} label={`${o}, ${name}`} className="nc-btn nc-answer fm-ans">
                                <span className="nc-opt-text">{o}</span>
                              </ThreadLink>
                            ) : (
                              <button
                                type="button"
                                className="nc-btn nc-answer fm-ans"
                                data-answer={o}
                                data-fate={fate}
                                data-case={readyMain ? "ready" : undefined}
                                aria-label={`${o}, reply to ${name}`}
                                aria-disabled={blocked ? "true" : undefined}
                                onClick={() => {
                                  if (!blocked) onAnswer(optNo(card, o), o);
                                }}
                              >
                                {forked && fate ? <FateGlyph fate={fate} /> : null}
                                <span className="nc-opt-text">{dropWord ? "Drop ticket" : o}</span>
                              </button>
                            )}
                            {w || parts.subs[i]?.length ? (
                              <div className="nc-dlg-why fm-why">
                                {w ? (typeof w === "string" ? <RefText text={w} /> : <Lines lines={w} />) : null}
                                {parts.subs[i]?.length ? <Markdown blocks={parts.subs[i] ?? []} kv className="md nc-md" /> : null}
                              </div>
                            ) : null}
                          </div>
                        );
                      })}
                    </div>
                  ) : null}

                  {options.length && blocked ? (
                    <p className="fm-note" role="status">
                      {blocked === "offline"
                        ? "The board is offline. Answers wait until it reconnects."
                        : "A reply to this card is already being sent."}
                    </p>
                  ) : null}

                  {card.loosePr?.branch ? (
                    <p className="fm-note">
                      Branch: <code>{card.loosePr.branch}</code>
                      {card.loosePr.baseBranch ? (
                        <>
                          {" -> "}
                          <code>{card.loosePr.baseBranch}</code>
                        </>
                      ) : null}
                    </p>
                  ) : null}

                  {!options.length && card.loosePr?.reason ? <p className="fm-note">{card.loosePr.reason}</p> : null}

                  {cleanedDetail ? (
                    <p className="fm-note">
                      <RefText text={cleanedDetail} />
                    </p>
                  ) : null}

                  {here ? (
                    <p className="nc-dlg-here fm-here">
                      <ThreadLink href={here.href} label={linkName(here.href, here.text)}>
                        {"↗ " + linkName(here.href, here.text)}
                      </ThreadLink>
                    </p>
                  ) : null}
                </section>

                {behind ? (
                  <div className="fm-behind">
                    <BehindLine behind={behind} broken={isFail(card)} />
                  </div>
                ) : null}

                {showTools ? (
                  <div className="fm-tool-row">
                    {canReply ? (
                      <button type="button" className="nc-btn nc-quiet fm-tool" aria-label={`Reply in your own words to ${name}`} onClick={() => onWrite("reply")}>
                        <Icon name="replyArrow" small />
                        {draft && store.draftMode(key) === "reply" ? "Finish your reply" : "Reply"}
                      </button>
                    ) : null}
                    {canDiscuss ? (
                      <button type="button" className="nc-btn nc-quiet fm-tool" aria-label={`Ask first about ${name}. Keeps this card open.`} onClick={() => onWrite("discuss")}>
                        <Icon name="discuss" small />
                        {draft && store.draftMode(key) === "discuss" ? "Finish your question" : "Ask first"}
                      </button>
                    ) : null}
                    {link && !options.some((o) => opensThread(card, o)) ? (
                      <ThreadLink href={link} label={`Open the thread for ${name}`} className="nc-btn nc-quiet fm-tool">
                        <Icon name="open" small />
                        {card.worker ? `Open ${card.worker.label}` : "Open the thread"}
                      </ThreadLink>
                    ) : null}
                  </div>
                ) : null}
              </aside>
            )}
          </div>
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

type After =
  | { kind: "back"; id: string; from: HTMLElement | null }
  | { kind: "answer"; id: string; key: string; n: number; option: string; from: HTMLElement | null }
  | { kind: "write"; id: string; key: string; mode: DraftMode; from: HTMLElement | null };

const usable = (el: HTMLElement | null): el is HTMLElement => !!el?.isConnected && !el.closest("[hidden]");

function press(tile: HTMLElement, key: string, n: number, option: string): boolean {
  if (tile.closest<HTMLElement>(".nc-item")?.dataset.key !== key) return false;
  const btn = tile.querySelector<HTMLButtonElement>(`button[data-opt="${n}"]`);
  if (!btn || btn.dataset.answer !== option) return false;
  btn.focus();
  btn.click();
  return true;
}

function write(tile: HTMLElement, key: string, mode: DraftMode): boolean {
  if (tile.closest<HTMLElement>(".nc-item")?.dataset.key !== key) return false;
  tile.dispatchEvent(new CustomEvent(mode === "discuss" ? DISCUSS_EVENT : REPLY_EVENT));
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

  const writeOn = (mode: DraftMode) => {
    if (!want || !card) return;
    after.current = { kind: "write", id: card.id, key: want.key, mode, from: want.from };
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
    const act = (tile: HTMLElement) => (a.kind === "write" ? write(tile, a.key, a.mode) : press(tile, a.key, a.n, a.option));
    if (cardGo) return cardGo(a.id, (tile) => void act(tile));
    const item = [...document.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.dataset.key === a.key);
    const tile = item?.querySelector<HTMLElement>("article.nc:not([data-stale])");
    if (!(tile && act(tile)) && usable(a.from)) a.from.focus();
  });

  const ask = card ? parseAsk(card, true) : null;
  const blocked = !card ? null : offline ? "offline" : sends.some((x) => x.id === card.id && x.inst === cardInstance(card) && x.phase !== "failed") ? "sending" : null;
  return (
    <FullContext.Provider value={open}>
      {children}
      {want && card && ask ? (
        <FullGuard key={want.gen} onFail={shut}>
          <FullMessage
            card={card}
            ask={ask}
            tile={tileText(card, ask, tree ? ticketTitle(ticketOf(card, tree)) : "")}
            blocked={blocked}
            onClose={shut}
            onLeave={leave}
            onAnswer={answer}
            onWrite={writeOn}
          />
        </FullGuard>
      ) : null}
    </FullContext.Provider>
  );
}
