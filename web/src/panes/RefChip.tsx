import { createContext, Fragment, useContext, useEffect, useState, type ReactNode } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { changeNum, changeRef, forgeTag, onForge } from "../forge";
import { useBoard } from "../store/react";
import { useInspector, type InspectTarget } from "./inspect";
import { Mark, type MarkState } from "./Mark";
import type { Inline } from "./markdown";
import { answerable, cardOptions, FAIL_KINDS, optNo, replyable } from "./needs";
import { ThreadLink } from "./NeedsYou";
import { refIndex, resolveTok, tokSplit, type Ref } from "./refs";
import "./refs.css";

type Tok = Extract<Inline, { t: "tok" }>;

const RefAt = createContext<number>(Number.NaN);

export function RefTime({ at, children }: { at: string | null | undefined; children: ReactNode }) {
  return <RefAt.Provider value={at ? Date.parse(at) : Number.NaN}>{children}</RefAt.Provider>;
}

export const CardGo = createContext<((id: string, then?: (card: HTMLElement) => void) => void) | null>(null);

export type TicketWhere = "issues" | "done" | "settled";

export const GoCheck = createContext<((pane: string) => boolean) | null>(null);
export const HELD_SAID = "Finish the dictation on the Needs you card, or close its note, first.";
const HELD_MS = 8000;
export const TicketGo = createContext<((thread: string, label: string, where: TicketWhere) => void) | null>(null);

export const RefLeave = createContext<(() => void) | null>(null);

export const REPLY_EVENT = "inspan:reply";
export const DISCUSS_EVENT = "inspan:discuss";
export const OPT_EVENT = "inspan:opt";

export const RefTab = createContext<-1 | undefined>(undefined);

function useLeave(): () => boolean {
  const composer = useOptionalComposer();
  const leave = useContext(RefLeave);
  const inspector = useInspector();
  return () => {
    let left = false;
    if (leave) {
      leave();
      left = true;
    }
    if (inspector.current) {
      inspector.close(false);
      left = true;
    }
    if (composer?.open) {
      composer.close(false);
      left = true;
    }
    return left;
  };
}

function useGo(): (target: InspectTarget, from: HTMLElement) => void {
  const { inspect } = useInspector();
  const leave = useLeave();
  return (target, from) => inspect(target, leave() ? null : from);
}

function useTicketGo(): (thread: string, label: string, where: TicketWhere, from: HTMLElement) => boolean {
  const ticketGo = useContext(TicketGo);
  const check = useContext(GoCheck);
  const leave = useLeave();
  const go = useGo();
  return (thread, label, where, from) => {
    if (!ticketGo) {
      go({ kind: "ticket", key: thread, worker: null }, from);
      return true;
    }
    if (check && !check(where === "issues" ? "issues" : "finished")) return false;
    leave();
    ticketGo(thread, label, where);
    return true;
  };
}

function useCardGo(): (c: PlacedCard, then?: (tile: HTMLElement) => void) => void {
  const cardGo = useContext(CardGo);
  const leave = useLeave();
  const { inspect } = useInspector();
  return (c, then) => {
    leave();
    if (!cardGo) return inspect({ kind: "card", key: c.id }, null);
    cardGo(c.id, (el) => {
      if (el.closest<HTMLElement>(".nc-item")?.dataset.key === cardKey(c)) then?.(el);
    });
  };
}

function CardActs({ c, name }: { c: PlacedCard; name: string }) {
  const go = useCardGo();
  const tab = useContext(RefTab);
  return (
    <>
      {(answerable(c) ? cardOptions(c) : []).map((o) => (
        <button
          key={o}
          type="button"
          tabIndex={tab}
          className="ref-btn"
          aria-label={`Show the ${o} answer on ${name}`}
          title={`Show the ${o} answer on ${name}`}
          onClick={(e) => {
            e.stopPropagation();
            go(c, (tile) => tile.querySelector<HTMLElement>(`[data-opt="${optNo(c, o)}"]`)?.focus());
          }}
        >
          {o}
        </button>
      ))}
      {replyable(c) ? (
        <button
          type="button"
          tabIndex={tab}
          className="ref-btn ref-quiet"
          aria-label={`Reply in your own words to ${name}`}
          onClick={(e) => {
            e.stopPropagation();
            go(c, (tile) => tile.dispatchEvent(new CustomEvent(REPLY_EVENT)));
          }}
        >
          Reply
        </button>
      ) : null}
    </>
  );
}

const WHERE_WORD: Record<TicketWhere, string> = { issues: "Issues in progress", done: "Finished, Done", settled: "Finished, Settled" };

function Dot({ state }: { state: MarkState }) {
  return (
    <span className="ref-dot" aria-hidden="true">
      <Mark state={state} word="" />
    </span>
  );
}

function Ext({ href, label, className, children }: { href: string; label: string; className?: string; children?: string }) {
  const tab = useContext(RefTab);
  return (
    <a className={className} href={href} tabIndex={tab} target="_blank" rel="noopener noreferrer" aria-label={label} title={label}>
      {children}
    </a>
  );
}

function Chip({ r }: { r: Ref }) {
  const tab = useContext(RefTab);
  const ticketGo = useTicketGo();
  const cardGo = useCardGo();
  const [held, setHeld] = useState(0);
  useEffect(() => {
    if (!held) return;
    const t = setTimeout(() => setHeld(0), HELD_MS);
    return () => clearTimeout(t);
  }, [held]);
  if (r.kind === "pr") {
    const { pr, mark, word } = r.chip;
    const name = `${changeRef(pr)}, ${word}${forgeTag(pr.url)}`;
    return (
      <span className="ref" data-ref="pr" title={name}>
        <Dot state={mark} />
        <ThreadLink href={pr.url} label={`Open ${name}`} tabIndex={tab}>{changeNum(pr)}</ThreadLink>
      </span>
    );
  }
  if (r.kind === "issue")
    return (
      <span className="ref" data-ref="issue" title={`Issue ${r.ref}`}>
        <Ext href={r.url} label={`Issue ${r.ref} ${onForge(r.url)}`}>
          {r.label}
        </Ext>
      </span>
    );
  if (r.kind === "commit") {
    const name = `Commit ${r.label}, ${r.what}`;
    return (
      <span className="ref" data-ref="commit" title={`Commit ${r.sha}, ${r.what}`}>
        {r.url ? (
          <Ext href={r.url} label={name}>
            {r.label}
          </Ext>
        ) : (
          <span className="rl">{r.label}</span>
        )}
      </span>
    );
  }
  if (r.kind === "card") {
    const c = r.c;
    const name = `card ${c.id}${c.label ? ` for ${c.label}` : ""}`;
    return (
      <span className="ref" data-ref="card" title={name}>
        <button
          type="button"
          tabIndex={tab}
          className="rl linkish"
          aria-label={`Go to ${name}`}
          onClick={(e) => {
            e.stopPropagation();
            cardGo(c);
          }}
        >
          <Dot state={c.kind === "report" ? "done" : FAIL_KINDS.has(c.kind) ? "fail" : "need"} />
          {c.id}
        </button>
        <CardActs c={c} name={`${c.id}${c.label ? ` ${c.label}` : ""}`} />
      </span>
    );
  }
  const name = `${r.label}, ${r.word}`;
  const open = r.link ? (
    <ThreadLink href={r.link} label={`Open ${r.kind === "worker" ? "worker thread" : "thread"} ${name}`} tabIndex={tab}>
      {r.label}
    </ThreadLink>
  ) : (
    <span className="rl">{r.label}</span>
  );
  if (r.kind === "worker")
    return (
      <span className="ref" data-ref="worker" title={name}>
        <Dot state={r.mk} />
        {open}
      </span>
    );
  const t = r.t;
  const card = r.cards[0];
  const where: TicketWhere = r.settled ? "settled" : t.done ? "done" : "issues";
  const goSaid = card ? `Go to card ${card.id} for ${r.label}` : `Show ${r.label} in ${WHERE_WORD[where]}`;
  return (
    <span className="ref" data-ref="ticket" title={name}>
      <Dot state={r.mk} />
      {open}
      {t.thread ? (
        <button
          type="button"
          tabIndex={tab}
          className="ri go"
          aria-label={goSaid}
          title={goSaid}
          onClick={(e) => {
            e.stopPropagation();
            if (card) cardGo(card);
            else setHeld(ticketGo(t.thread ?? "", r.label, where, e.currentTarget) ? 0 : Date.now());
          }}
        />
      ) : null}
      <span className="sr" role="status">
        {held ? HELD_SAID : ""}
      </span>
      {r.gh ? <Ext className="ri gh" href={r.gh} label={`Issue ${r.issue} ${onForge(r.gh)}`} /> : null}
    </span>
  );
}

export function RefTok({ tok }: { tok: Tok }) {
  const until = useContext(RefAt);
  const board = useBoard((s) => s.board);
  const r = board ? resolveTok(refIndex(board), tok, until) : null;
  return r ? <Chip r={r} /> : <>{tok.id + tok.cut}</>;
}

export function CardLink({ id }: { id: string }) {
  const c = useBoard((s) => s.board?.cards.find((x) => x.id === id));
  const go = useCardGo();
  if (!c) return <>{id}</>;
  const name = `card ${c.id}${c.label ? ` for ${c.label}` : ""}`;
  return (
    <span className="ref" data-ref="card" title={name}>
      <button
        type="button"
        className="rl linkish"
        aria-label={`Go to ${name}`}
        onClick={(e) => {
          e.stopPropagation();
          go(c);
        }}
      >
        <Dot state={c.kind === "report" ? "done" : FAIL_KINDS.has(c.kind) ? "fail" : "need"} />
        {c.label ? `${c.label} ${c.id}` : c.id}
      </button>
    </span>
  );
}

export function RefText({ text }: { text: string }) {
  return (
    <>
      {tokSplit(text).map((p, i) => (
        <Fragment key={i}>{p.t === "text" ? p.s : <RefTok tok={p} />}</Fragment>
      ))}
    </>
  );
}
