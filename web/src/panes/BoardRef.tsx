import { createContext, Fragment, useCallback, useContext, useState, useSyncExternalStore, type MouseEvent, type ReactNode } from "react";
import { cardKey } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useOptionalBoardStore } from "../store/react";
import type { BoardStore } from "../store/store";
import { refBoard, refTok, type Ref } from "./boardRefs";
import { cardAct, type CardAct } from "./cardActs";
import { useCardJump } from "./cardJump";
import { useInspector } from "./inspect";
import { Mark } from "./Mark";
import { FAIL_KINDS, plain } from "./needs";
import { tokId, tokSplit, type Tok } from "./tokens";
import "./refs.css";

const RefAtContext = createContext<string | null | undefined>(undefined);

export function RefAt({ at, children }: { at: string | null | undefined; children: ReactNode }) {
  return <RefAtContext.Provider value={at}>{children}</RefAtContext.Provider>;
}

const noSub = () => () => {};

function useBoardState(): BoardState | null {
  const store = useOptionalBoardStore();
  return useSyncExternalStore(store ? store.subscribe : noSub, () => store?.getState().board ?? null);
}

function useOpen(store: BoardStore | null, href: string) {
  return (e: MouseEvent<HTMLAnchorElement>) => {
    if (!store || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    if (store.openThread(href)) e.preventDefault();
  };
}

function Out({ href, label, title, children }: { href: string; label: string; title?: string; children: ReactNode }) {
  const open = useOpen(useOptionalBoardStore(), href);
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" aria-label={label} title={title} onClick={open}>
      {children}
    </a>
  );
}

const RefLeaveContext = createContext<(() => void) | null>(null);

export function RefLeave({ leave, children }: { leave: () => void; children: ReactNode }) {
  return <RefLeaveContext.Provider value={leave}>{children}</RefLeaveContext.Provider>;
}

const RefSayContext = createContext<((text: string) => void) | null>(null);

export function RefSay({ say, children }: { say: (text: string) => void; children: ReactNode }) {
  return <RefSayContext.Provider value={say}>{children}</RefSayContext.Provider>;
}

function useGoCard(): { go: (card: PlacedCard, act?: CardAct) => void; leave: () => void; said: string } {
  const store = useOptionalBoardStore();
  const leave = useContext(RefLeaveContext);
  const shell = useContext(RefSayContext);
  const [own, setOwn] = useState("");
  const setSaid = shell ?? setOwn;
  const said = shell ? "" : own;
  const gone = useCallback(
    (card: PlacedCard) => {
      const held = (store?.getState().board?.cards ?? []).some((c) => cardKey(c) === cardKey(card));
      setSaid(held ? `${card.id} is hidden by the filter.` : `${card.id} is no longer waiting.`);
    },
    [store, setSaid],
  );
  const jump = useCardJump(gone);
  const out = useCallback(() => leave?.(), [leave]);
  const go = useCallback(
    (card: PlacedCard, act?: CardAct) => {
      setSaid("");
      out();
      jump(card, act ? () => cardAct(cardKey(card), act) : undefined);
    },
    [jump, out, setSaid],
  );
  return { go, leave: out, said };
}

function Said({ text }: { text: string }) {
  return (
    <span className="sr" role="status">
      {text}
    </span>
  );
}

const cardMk = (c: PlacedCard) => (FAIL_KINDS.has(c.kind) ? "fail" : c.kind === "report" ? "adv" : "need");
const cardName = (c: PlacedCard) => (c.label ? `${c.id} ${c.label}` : c.id);

function CardRef({ card }: { card: PlacedCard }) {
  const { go, said } = useGoCard();
  const options = card.ticket || card.flow ? card.options : [];
  return (
    <span className="ref" data-ref="card" title={plain(card.text) || undefined}>
      <button type="button" className="rl" aria-label={`Go to card ${cardName(card)}`} onClick={() => go(card)}>
        <Mark state={cardMk(card)} word={card.id} />
      </button>
      {options.map((o) => (
        <button key={o} type="button" className="rb" aria-label={`${o}, reply to ${cardName(card)}`} onClick={() => go(card, { kind: "answer", text: o })}>
          {o}
        </button>
      ))}
      {card.ticket ? (
        <button type="button" className="rb rq" aria-label={`Reply in your own words to ${cardName(card)}`} onClick={() => go(card, { kind: "reply" })}>
          Reply
        </button>
      ) : null}
      <Said text={said} />
    </span>
  );
}

function TicketRef({ r }: { r: Extract<Ref, { kind: "ticket" }> }) {
  const { inspect } = useInspector();
  const { go, leave, said } = useGoCard();
  const name = `${r.label}, ${r.word}`;
  const card = r.cards[0];
  const thread = r.t.thread;
  const where = card ? `Go to card ${card.id} for ${r.label}` : `Inspect ${r.label}`;
  return (
    <span className="ref" data-ref="ticket" title={name}>
      <Mark state={r.mk} word="" />
      {r.link ? (
        <Out href={r.link} label={`Open thread ${name}`}>
          {r.label}
        </Out>
      ) : (
        <span className="rl">{r.label}</span>
      )}
      {thread ? (
        <button
          type="button"
          className="ri go"
          aria-label={where}
          title={where}
          onClick={(e) => {
            if (card) return go(card);
            leave();
            inspect({ kind: "ticket", key: thread, worker: null }, e.currentTarget);
          }}
        />
      ) : null}
      {r.gh ? <a className="ri gh" href={r.gh} target="_blank" rel="noopener noreferrer" aria-label={`Issue ${r.issue} on GitHub`} title={`Issue ${r.issue} on GitHub`} /> : null}
      <Said text={said} />
    </span>
  );
}

function WorkerRef({ r }: { r: Extract<Ref, { kind: "worker" }> }) {
  const name = `${r.label}, ${r.word}`;
  return (
    <span className="ref" data-ref="worker" title={name}>
      <Mark state={r.mk} word="" />
      {r.link ? (
        <Out href={r.link} label={`Open worker thread ${name}`}>
          {r.label}
        </Out>
      ) : (
        <span className="rl">{r.label}</span>
      )}
    </span>
  );
}

function LinkRef({ kind, href, label, title, name }: { kind: string; href: string | null; label: string; title: string; name: string }) {
  return (
    <span className="ref" data-ref={kind} title={title}>
      {href ? (
        <a href={href} target="_blank" rel="noopener noreferrer" aria-label={name}>
          {label}
        </a>
      ) : (
        <span className="rl">{label}</span>
      )}
    </span>
  );
}

function PrRef({ r }: { r: Extract<Ref, { kind: "pr" }> }) {
  const { pr, mark, said } = r.chip;
  return (
    <span className="ref rp" data-ref="pr">
      <Out href={pr.url} label={`PR #${pr.number} ${said}`}>
        <Mark state={mark} word={r.label} pill />
      </Out>
    </span>
  );
}

export function RefChip({ r }: { r: Ref }) {
  if (r.kind === "pr") return <PrRef r={r} />;
  if (r.kind === "ticket") return <TicketRef r={r} />;
  if (r.kind === "worker") return <WorkerRef r={r} />;
  if (r.kind === "issue") return <LinkRef kind="issue" href={r.url} label={r.label} title={`Issue ${r.ref}`} name={`Issue ${r.ref} on GitHub`} />;
  if (r.kind === "commit") return <LinkRef kind="commit" href={r.url} label={r.label} title={`Commit ${r.sha}, ${r.what}`} name={`Commit ${r.label}, ${r.what}`} />;
  return <CardRef card={r.card} />;
}

export function RefTok({ n }: { n: Tok }) {
  const board = useBoardState();
  const at = useContext(RefAtContext);
  const r = board ? refTok(refBoard(board), n, at) : null;
  return r ? <RefChip r={r} /> : <>{tokId(n)}</>;
}

export function RefText({ text, at }: { text: string; at?: string | null }) {
  const body = tokSplit(text, true).map((n, i) => (n.t === "tok" ? <RefTok key={i} n={n} /> : <Fragment key={i}>{n.s}</Fragment>));
  return at === undefined ? <>{body}</> : <RefAt at={at}>{body}</RefAt>;
}
