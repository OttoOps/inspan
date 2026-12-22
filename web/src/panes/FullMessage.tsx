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
  type FormEvent,
  type MutableRefObject,
  type ReactNode,
} from "react";
import { useTriageFocus } from "../layout/triageFocus";
import { cardInstance, cardKey, type CardMessage } from "../api/board";
import { isApiError } from "../api/errors";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { DEFAULT_UNDO_SECS } from "../api/undo";
import { Icon } from "../layout/icons";
import { useBoard, useBoardStore } from "../store/react";
import type { DraftMode } from "../store/store";
import { DictBox, MicButton, useDictSlot, useOptionalDictation, useOptionalDictSnapshot } from "../voice/Voice";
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
  dismissable,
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
import { CardGo, RefLeave, RefText, RefTime } from "./RefChip";
import { fromLocalInput, localInput, snoozePresets, tomorrowAt, tooLong } from "./snooze";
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

const quoteStr = (s: string) => `\u201c${s}\u201d`;
const discussable = (card: PlacedCard) => !!card.ticket && !card.flow && !card.moveOffer;
const isDropTicket = (card: PlacedCard, opt: string, askText: string) =>
  isFail(card) && opt === "drop" && /^Retry,? or drop the ticket\?$/i.test(askText);

type RichChunk =
  | { t: "md"; text: string }
  | { t: "code"; lang: string; code: string }
  | { t: "quote"; text: string };

function splitRichChunks(src: string): RichChunk[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const out: RichChunk[] = [];
  let mdBuf: string[] = [];
  let i = 0;
  const flushMd = () => {
    const text = mdBuf.join("\n").trim();
    if (text) out.push({ t: "md", text });
    mdBuf = [];
  };
  while (i < lines.length) {
    const line = lines[i] ?? "";
    const fence = /^(`{3,}|~{3,})([^\s`~]*)\s*$/.exec(line);
    if (fence) {
      const marker = fence[1] ?? "```";
      const ch = marker[0] ?? "`";
      const len = marker.length;
      const lang = fence[2] ?? "";
      const codeLines: string[] = [];
      let j = i + 1;
      let closed = false;
      while (j < lines.length) {
        const l = lines[j] ?? "";
        const closeRe = new RegExp(`^\\s*${ch === "`" ? "`" : "~"}{${len},}\\s*$`);
        if (closeRe.test(l)) {
          closed = true;
          j += 1;
          break;
        }
        codeLines.push(l);
        j += 1;
      }
      if (closed || codeLines.length > 0) {
        flushMd();
        out.push({ t: "code", lang, code: codeLines.join("\n") });
        i = j;
        continue;
      }
    }
    if (/^\s{0,3}>\s?/.test(line)) {
      const qLines: string[] = [];
      while (i < lines.length && /^\s{0,3}>\s?/.test(lines[i] ?? "")) {
        qLines.push((lines[i] ?? "").replace(/^\s{0,3}>\s?/, ""));
        i += 1;
      }
      flushMd();
      out.push({ t: "quote", text: qLines.join("\n").trim() });
      continue;
    }
    mdBuf.push(line);
    i += 1;
  }
  flushMd();
  return out;
}

function ReaderText({
  src,
  options,
  decide,
  className,
}: {
  src: string;
  options: readonly string[];
  decide: boolean;
  className?: string;
}) {
  const chunks = useMemo(() => splitRichChunks(src), [src]);
  const rendered = useMemo(() => {
    const used = new Set<string>();
    return chunks.map((c) => {
      if (c.t !== "md") return c;
      const remaining = options.filter((o) => !used.has(o));
      const p = gateParts(remaining, c.text, decide);
      remaining.forEach((o, i) => {
        if (p.why[i]) used.add(o);
      });
      return { t: "md" as const, blocks: p.blocks };
    });
  }, [chunks, options, decide]);
  return (
    <div className={className ?? "md nc-md fm-md"}>
      {rendered.map((c, idx) => {
        if (c.t === "code") {
          return (
            <figure key={idx} className="fm-code-block">
              {c.lang ? <figcaption className="fm-code-lang">{c.lang}</figcaption> : null}
              <pre>
                <code>{c.code}</code>
              </pre>
            </figure>
          );
        }
        if (c.t === "quote") {
          return (
            <blockquote key={idx} className="fm-blockquote">
              <Markdown blocks={mdBlocks(c.text)} kv className="md nc-md" />
            </blockquote>
          );
        }
        return c.blocks.length ? <Markdown key={idx} blocks={c.blocks} kv className="md nc-md" /> : null;
      })}
    </div>
  );
}

const UNDO_TICK_MS = 200;
const DRAIN: Keyframe[] = [{ transform: "scaleX(1)" }, { transform: "scaleX(0)" }];

function UndoBar({ until, ms, counting }: { until: number; ms: number; counting: boolean }) {
  const fill = useRef<HTMLSpanElement>(null);
  const secs = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const bar = fill.current;
    if (!bar) return;
    if (!counting || ms <= 0) {
      bar.style.transform = "scaleX(0)";
      return;
    }
    const left = () => Math.max(0, until - performance.now());
    const drain = typeof bar.animate === "function" ? bar.animate(DRAIN, { duration: ms, easing: "linear", fill: "both" }) : null;
    if (drain) drain.startTime = until - ms;
    const paint = () => {
      const l = left();
      if (!drain) bar.style.transform = `scaleX(${(l / ms).toFixed(3)})`;
      if (secs.current) secs.current.textContent = `${Math.ceil(l / 1000)}s`;
    };
    paint();
    const timer = setInterval(paint, UNDO_TICK_MS);
    return () => {
      clearInterval(timer);
      drain?.cancel();
    };
  }, [until, ms, counting]);
  return (
    <span className="nc-undo-bar" aria-hidden="true">
      <span className="nc-undo-track" aria-hidden="true">
        <span className="nc-undo-fill" ref={fill} />
      </span>
      {counting ? <span className="nc-undo-secs num" aria-hidden="true" ref={secs} /> : null}
    </span>
  );
}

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
  onDismiss,
}: {
  card: PlacedCard;
  ask: Ask;
  tile: TileText;
  blocked: "offline" | "sending" | null;
  onClose: () => void;
  onLeave: () => void;
  onAnswer: (n: number, option: string) => void;
  onDismiss: () => void;
}) {
  const store = useBoardStore();
  const key = cardKey(card);
  const causes = useBoard((s) => s.board?.causes);
  const tree = useBoard((s) => s.board?.tree);
  const flowData = useBoard((s) => s.flow.data);
  const flowOn = useBoard((s) => !!s.flow.data?.enabled);
  const send = useBoard((s) => s.sends.find((x) => x.key === key) ?? null);
  const snoozeBusy = useBoard((s) => s.snoozeBusy.includes(key));
  const undoSecs = useBoard((s) => s.board?.service.undoSecs || DEFAULT_UNDO_SECS);
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const replyInput = useRef<HTMLInputElement>(null);
  const snoozeAt = useRef<HTMLInputElement>(null);
  const snoozeWhy = useRef<HTMLInputElement>(null);
  const undoBtn = useRef<HTMLButtonElement>(null);
  const hid = useId();
  const [msg, setMsg] = useState<Loaded>({ state: "loading" });
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [thread, setThread] = useState<ThreadContext>({ state: "loading" });
  const now = useNow(AGE_TICK_MS);
  const close = useRef(onClose);
  close.current = onClose;
  const leave = useRef(onLeave);
  leave.current = onLeave;

  const existingDraft = store.draft(key);
  const [box, setBox] = useState<DraftMode | null>(existingDraft ? store.draftMode(key) : null);
  const [draft, setDraftState] = useState(existingDraft);
  const [snoozing, setSnoozing] = useState(false);
  const [snoozeOpen, setSnoozeOpen] = useState(false);
  const [snoozeErr, setSnoozeErr] = useState("");
  const [notice, setNotice] = useState("");
  const [whole, setWhole] = useState(false);

  const dict = useOptionalDictation();
  const dictSnap = useOptionalDictSnapshot();
  const dictSlot = `reply:dlg:${key}`;
  const dictating = dictSnap?.session?.slot === dictSlot;

  const canReply = replyable(card);
  const canDiscuss = discussable(card);
  const canDismiss = dismissable(card);
  const offline = blocked === "offline";
  const waiting = send !== null && send.phase !== "failed";
  const who = card.label ?? card.id;
  const name = cardName(card);

  const setDraft = (value: string, mode: DraftMode = box ?? "reply") => {
    setDraftState(value);
    store.setDraft(key, value, `${who}, ${quoteStr(untok(tile.rest || tile.lead))}`, mode);
  };

  useDictSlot(dictSlot, {
    label: `${box === "discuss" ? "Question" : "Reply"} for ${name}`,
    read: () => {
      const f = replyInput.current;
      if (!f) return null;
      const n = f.value.length;
      const a = typeof f.selectionStart === "number" ? Math.min(f.selectionStart, n) : n;
      const b = typeof f.selectionEnd === "number" ? Math.min(Math.max(f.selectionEnd, a), n) : a;
      return { value: f.value, start: a, end: b };
    },
    write: (v, c) => {
      const f = replyInput.current;
      if (f) {
        f.value = v;
        f.setSelectionRange(c, c);
      }
      setDraft(v);
    },
    submit: () => {
      const trimmed = draft.trim();
      if (!trimmed || blocked) return;
      const mode = box ?? "reply";
      setDraft("", mode);
      setBox(null);
      if (mode === "discuss") {
        store.discussCard(card, trimmed);
        setNotice(`Asking ${who} ${quoteStr(trimmed)} in ${undoSecs}s.`);
      } else {
        store.answerCard(card, trimmed);
        setNotice(`Sending ${quoteStr(trimmed)} to ${who} in ${undoSecs}s.`);
      }
    },
    focus: () => replyInput.current?.focus(),
    holds: (el) => !!dialog.current?.contains(el),
    inst: () => {
      const cur = store.getState().board?.cards.find((c) => c.id === card.id);
      return cur ? cardInstance(cur) : "gone";
    },
    blocked: () => (canReply ? "" : "this card has no ticket to answer"),
  });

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

  useEffect(() => {
    if (box) replyInput.current?.focus();
  }, [box]);

  useEffect(() => {
    if (snoozing) snoozeAt.current?.focus();
  }, [snoozing]);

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
  const full = ok ? parseAsk({ text: act, label: card.label, prUrl: sought ? null : card.prUrl, repo: card.repo }, true, false) : ask;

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
  const ageText = age(card.at, now) || card.atLocal;
  const rawWriter = (msg.state === "ok" && msg.from) || "";
  const safeFrom = rawWriter && !/^(?:mcp:|wf\.|t3\.|th-|thread-)/i.test(rawWriter) ? rawWriter : "";
  const writer = card.worker?.label || safeFrom || "";

  const cleanedDetail = useMemo(() => {
    if (ok || esc) return "";
    const base = pair ? pair.note : rawContext;
    const cleaned = base
      .replace(/\s*-\s*["“][^"”]+["”]:\s*.*$/s, "")
      .replace(/\s+/g, " ")
      .trim();
    if (!cleaned) return "";
    if (askNorm(cleaned) === askNorm(headAskText)) return "";
    if (facts.checks.some((x) => x.sign === "pass") && /^checks are green\.?$/i.test(cleaned)) return "";
    return cleaned;
  }, [ok, esc, pair, rawContext, headAskText, facts.checks]);

  const hasDetails = !!card.handle && !(ok && !raw && parts.blocks.length === 0);
  const nothingMore =
    !card.exception &&
    !card.plan &&
    !group &&
    (!card.handle || (ok && !raw && parts.blocks.length === 0)) &&
    threadQuiet &&
    (!said0 || same || echo);

  const hasRichMarkdown = ok && !raw && parts.blocks.length > 0 && splitRichChunks(shown).some((c) => c.t !== "md");

  const submitReply = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = draft.trim();
    if (!trimmed || blocked) return;
    const mode = box ?? "reply";
    setDraft("", mode);
    setBox(null);
    if (mode === "discuss") {
      store.discussCard(card, trimmed);
      setNotice(`Asking ${who} ${quoteStr(trimmed)} in ${undoSecs}s.`);
    } else {
      store.answerCard(card, trimmed);
      setNotice(`Sending ${quoteStr(trimmed)} to ${who} in ${undoSecs}s.`);
    }
  };

  const submitSnooze = async (e: FormEvent) => {
    e.preventDefault();
    if (blocked || snoozeBusy) return;
    const until = fromLocalInput(snoozeAt.current?.value ?? "");
    const readyWhen = snoozeWhy.current?.value ?? "";
    if (until === null || until <= Date.now()) {
      setSnoozeErr("Pick a future time.");
      return;
    }
    if (tooLong(readyWhen)) {
      setSnoozeErr("Shorten the reason.");
      return;
    }
    setSnoozeErr("");
    const okSnooze = await store.snoozeCard(card, until, readyWhen);
    if (okSnooze) {
      setSnoozing(false);
      setSnoozeOpen(false);
      close.current();
    } else {
      setSnoozeErr("The board could not snooze this card.");
    }
  };

  const applyPreset = async (until: number) => {
    if (blocked || snoozeBusy) return;
    setSnoozeOpen(false);
    const okSnooze = await store.snoozeCard(card, until);
    if (okSnooze) close.current();
    else setNotice("The board could not snooze this card.");
  };

  const undo = () => {
    if (store.undo(key)) setNotice("Cancelled. Nothing was sent.");
  };

  const sent = send?.phase === "sent";
  const sendWhat = !send
    ? ""
    : send.kind === "dismiss"
      ? `${sent ? "Dismissed" : "Dismissing"} ${card.id}`
      : send.kind === "discuss"
        ? `${sent ? "Asked" : "Asking"} ${who} ${quoteStr(send.text)}`
        : `${sent ? "Sent" : "Sending"} ${quoteStr(send.text)} to ${who}`;

  const isSplit = !card.exception && hasDetails && msg.state === "ok" && !nothingMore;
  const mergeMatch = !parts.ask && !esc && decision.sure && decision.change && decision.target && /^Merge\s+/i.test(decision.pre)
    ? /\bat (?:head )?([0-9a-f]{7,40})\b/i.exec(headAskText || card.text)
    : null;
  const mergeHeadline = !parts.ask && !esc && decision.sure && decision.change && decision.target && /^Merge\s+/i.test(decision.pre);
  const headSha = mergeMatch ? mergeMatch[1]!.slice(0, 7) : null;
  const showTools = !card.exception && (canReply || canDiscuss || canDismiss || options.length > 0 || !!link);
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
          data-compact={nothingMore ? "" : undefined}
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
            if (snoozeOpen) {
              e.preventDefault();
              e.stopPropagation();
              setSnoozeOpen(false);
              return;
            }
            if (snoozing) {
              e.preventDefault();
              e.stopPropagation();
              setSnoozing(false);
              return;
            }
            if (box && !draft && !dictating && dialog.current?.contains(e.target as Node) && (e.target as HTMLElement).tagName === "INPUT") {
              e.preventDefault();
              e.stopPropagation();
              setBox(null);
              return;
            }
            e.preventDefault();
            e.stopPropagation();
            close.current();
          }}
          onClick={(e) => {
            if (e.target === dialog.current && !dictating) close.current();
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
                  {draft ? <span className="fm-draft-badge">Draft saved</span> : null}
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
                  <h3>Details</h3>
                  {raw ? (
                    <pre className="nc-raw fm-raw">{untok(led ? shown : msg.text)}</pre>
                  ) : ok ? (
                    hasRichMarkdown ? (
                      <ReaderText src={shown} options={options} decide={!led} className="md nc-md fm-md" />
                    ) : (
                      <Markdown blocks={parts.blocks} kv className="md nc-md fm-md" />
                    )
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
                        <button type="button" className="nc-btn nc-quiet fm-retry" onClick={() => setLoadAttempt((n) => n + 1)}>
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
                      <ReaderText src={said0} options={[]} decide={false} className="md nc-md nc-quote fm-quote fm-md" />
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
                  ) : rows ? null : mergeHeadline ? (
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
                  ) : (
                    <p className="nc-dlg-ask fm-ask">{full.ask ? <RefText text={full.ask} /> : card.id}</p>
                  )}
                  {tileSaid && !esc ? (
                    <p className="nc-dlg-meta nc-dlg-tile fm-tile">
                      On the card: <RefText text={tileSaid} />
                    </p>
                  ) : null}

                  {waiting && send ? (
                    <div className="nc-sending insp-sending fm-sending" data-phase={send.phase} data-fate={fateOf(card, send.text, send.kind)}>
                      <FateGlyph fate={fateOf(card, send.text, send.kind)} />
                      <button type="button" className="nc-what" aria-expanded={whole} data-open={whole ? "true" : undefined} onClick={() => setWhole((v) => !v)}>
                        {sent ? `${sendWhat}. Waiting for the ticket.` : sendWhat}
                      </button>
                      {send.phase === "waiting" ? (
                        <button ref={undoBtn} type="button" className="nc-btn nc-undo" aria-label={`Undo ${send.text ? quoteStr(send.text) : card.id}`} onClick={undo}>
                          Undo
                        </button>
                      ) : null}
                      <UndoBar until={send.until} ms={send.ms} counting={send.phase === "waiting"} />
                    </div>
                  ) : options.length ? (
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

                  {options.length && blocked && !waiting ? (
                    <p className="fm-note" role="status">
                      {blocked === "offline"
                        ? "The board is offline. Answers wait until it reconnects."
                        : "A reply to this card is already being sent."}
                    </p>
                  ) : null}

                  {send?.phase === "failed" && send.error ? (
                    <p className="nc-err fm-err" role="alert">
                      {send.error}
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
                  <div className="fm-tools">
                    <div className="fm-tool-row">
                      {canReply ? (
                        <button
                          type="button"
                          className="nc-btn nc-quiet fm-tool"
                          aria-expanded={box === "reply"}
                          onClick={() => {
                            setSnoozeOpen(false);
                            setSnoozing(false);
                            setBox((cur) => (cur === "reply" ? null : "reply"));
                          }}
                        >
                          <Icon name="replyArrow" small />
                          Reply
                        </button>
                      ) : null}
                      {canDiscuss ? (
                        <button
                          type="button"
                          className="nc-btn nc-quiet fm-tool"
                          aria-expanded={box === "discuss"}
                          onClick={() => {
                            setSnoozeOpen(false);
                            setSnoozing(false);
                            setBox((cur) => (cur === "discuss" ? null : "discuss"));
                          }}
                        >
                          <Icon name="discuss" small />
                          Ask first
                        </button>
                      ) : null}
                      {!offline && !waiting ? (
                        <button
                          type="button"
                          className="nc-btn nc-quiet fm-tool"
                          aria-expanded={snoozeOpen || snoozing}
                          onClick={() => setSnoozeOpen((o) => !o)}
                        >
                          <Icon name="snooze" small />
                          Snooze
                        </button>
                      ) : null}
                      {canDismiss && !waiting ? (
                        <button
                          type="button"
                          className="nc-btn nc-quiet fm-tool"
                          aria-disabled={blocked ? "true" : undefined}
                          onClick={() => {
                            if (!blocked) onDismiss();
                          }}
                        >
                          <Icon name="dismiss" small />
                          Dismiss
                        </button>
                      ) : null}
                      {link && !options.some((o) => opensThread(card, o)) ? (
                        <ThreadLink href={link} label={`Open the thread for ${cardName(card)}`} className="nc-btn nc-quiet fm-tool fm-tool-end">
                          <Icon name="open" small />
                          {card.worker ? `Open ${card.worker.label}` : "Open the thread"}
                        </ThreadLink>
                      ) : null}
                    </div>

                    {snoozeOpen && !snoozing ? (
                      <div className="fm-snooze-presets" role="group" aria-label="Snooze options">
                        {snoozePresets(now).map((p) => (
                          <button
                            key={p.key}
                            type="button"
                            className="nc-btn nc-quiet fm-preset"
                            disabled={snoozeBusy}
                            onClick={() => void applyPreset(p.until(Date.now()))}
                          >
                            {p.label}
                          </button>
                        ))}
                        <button
                          type="button"
                          className="nc-btn nc-quiet fm-preset"
                          onClick={() => {
                            setSnoozeOpen(false);
                            setSnoozing(true);
                          }}
                        >
                          Snooze until…
                        </button>
                      </div>
                    ) : null}

                    {snoozing ? (
                      <form className="nc-snooze fm-snooze" aria-label={`Snooze ${name}`} onSubmit={(e) => void submitSnooze(e)}>
                        <label className="nc-snooze-field">
                          <span>Wake at</span>
                          <input ref={snoozeAt} type="datetime-local" required defaultValue={localInput(tomorrowAt(Date.now()))} aria-invalid={snoozeErr ? "true" : undefined} />
                        </label>
                        <label className="nc-snooze-field">
                          <span>Ready when (optional)</span>
                          <input ref={snoozeWhy} type="text" autoComplete="off" placeholder="What it waits for" />
                        </label>
                        <span className="nc-snooze-btns">
                          <button type="submit" className="nc-btn" disabled={snoozeBusy}>
                            Snooze
                          </button>
                          <button type="button" className="nc-btn nc-quiet" onClick={() => setSnoozing(false)}>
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

                    {box ? (
                      <form className="nc-reply fm-reply" data-mode={box} onSubmit={submitReply}>
                        <input
                          ref={replyInput}
                          type="text"
                          autoComplete="off"
                          aria-label={box === "discuss" ? `Ask about ${name}` : `Reply to ${name}`}
                          placeholder={box === "discuss" ? "Ask about this card" : "Reply in your own words"}
                          value={draft}
                          onChange={(e) => {
                            setDraft(e.target.value, box);
                            dict?.typed(dictSlot);
                          }}
                        />
                        {dict ? <MicButton slot={dictSlot} label={box === "discuss" ? `Dictate a question about ${name}` : `Dictate a reply to ${name}`} /> : null}
                        <button type="submit" className="nc-btn" aria-disabled={blocked || !draft.trim() ? "true" : undefined}>
                          {box === "discuss" ? "Ask" : "Send"}
                        </button>
                        {dict ? <DictBox slot={dictSlot} onFocusField={() => replyInput.current?.focus()} /> : null}
                      </form>
                    ) : null}

                    {notice ? (
                      <p className="fm-note" role="status">
                        {notice}
                      </p>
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
  | { kind: "answer"; id: string; key: string; n: number; option: string; from: HTMLElement | null };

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
  const store = useBoardStore();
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

  const dismiss = () => {
    if (!want || !card) return;
    store.dismissCard(card);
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
          <FullMessage
            card={card}
            ask={ask}
            tile={tileText(card, ask, tree ? ticketTitle(ticketOf(card, tree)) : "")}
            blocked={blocked}
            onClose={shut}
            onLeave={leave}
            onAnswer={answer}
            onDismiss={dismiss}
          />
        </FullGuard>
      ) : null}
    </FullContext.Provider>
  );
}
