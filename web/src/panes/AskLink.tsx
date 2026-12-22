import { useCallback, useContext, type MouseEvent } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter } from "../filter/FilterProvider";
import { WorkbenchContext } from "../layout/context";
import type { WorkbenchController } from "../layout/controller";
import { PaneNavHostContext, useRevealPane, type PaneNavHost, type RevealPane } from "../layout/nav";
import { BACK_MARK } from "../shell/backStep";
import { focusFirst, rowAt, rowIn } from "./focusBack";
import { FAIL_KINDS, isMergeGate } from "./needs";
import { showAllFor, snoozedHeadFor } from "./NeedsYou";
import type { TreePr } from "./tickets";
import "./askLink.css";

const JUMP_FRAMES = 30;
const ASK_MARK = "inspanAsk";

export type AskTone = "fail" | "report" | "gate";

export function askTone(c: Pick<PlacedCard, "kind">): AskTone {
  return FAIL_KINDS.has(c.kind) ? "fail" : c.kind === "report" ? "report" : "gate";
}

const WORD: Record<AskTone, string> = { fail: "blocker", report: "report", gate: "decision" };

export function askWord(c: Pick<PlacedCard, "kind">): string {
  return WORD[askTone(c)];
}

interface Origin {
  token: string;
  pane: string;
  scope: string;
  home: boolean;
  ask: string;
  row: string | null;
  el: HTMLElement;
  root: HTMLElement;
  reveal: RevealPane;
  max: WorkbenchController | null;
}

let origins: Origin[] = [];
let here = -1;
let listening = false;
let seq = 0;

const shown = (el: Element | null | undefined): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

function stateOf(): Record<string, unknown> {
  const s: unknown = window.history.state;
  return s && typeof s === "object" ? { ...(s as Record<string, unknown>) } : {};
}

const KEEP_MS = 3000;

function keepInRow(pane: HTMLElement, to: HTMLElement, key: string): void {
  const seen = new MutationObserver(() => {
    if (to.isConnected) return;
    stop();
    if (document.activeElement && document.activeElement !== document.body) return;
    const row = [...pane.querySelectorAll<HTMLElement>("[data-key]")].find((x) => x.dataset.key === key);
    if (focusFirst(rowAt(row))) document.activeElement?.scrollIntoView?.({ block: "nearest" });
  });
  const stop = () => {
    seen.disconnect();
    clearTimeout(timer);
    document.removeEventListener("focusin", moved, true);
  };
  const moved = (e: FocusEvent) => {
    if (e.target !== to) stop();
  };
  const timer = setTimeout(stop, KEEP_MS);
  seen.observe(pane, { childList: true, subtree: true });
  document.addEventListener("focusin", moved, true);
}

function returnTo(o: Origin): void {
  o.reveal(o.pane);
  if (o.root.isConnected) o.max?.maximize(o.pane);
  let left = JUMP_FRAMES;
  const land = () => {
    const pane = document.querySelector<HTMLElement>(o.scope);
    const row = pane && o.row ? [...pane.querySelectorAll<HTMLElement>("[data-key]")].find((x) => x.dataset.key === o.row) : undefined;
    const same = pane ? [...(row ?? pane).querySelectorAll<HTMLElement>("[data-ask]")].find((x) => (x.dataset.requestKey ?? x.dataset.ask) === o.ask) : undefined;
    const to = [o.el, same].find(shown);
    if (to && focusFirst(to)) {
      to.scrollIntoView?.({ block: "nearest" });
      if (pane && o.row) keepInRow(pane, to, o.row);
      return;
    }
    if (left-- > 0) requestAnimationFrame(land);
    else if (focusFirst(rowAt(row), rowIn(pane), o.home ? pane : null)) document.activeElement?.scrollIntoView?.({ block: "nearest" });
  };
  requestAnimationFrame(land);
}

function onPop(): void {
  const at = stateOf()[ASK_MARK];
  const i = typeof at === "string" ? origins.findIndex((o) => o.token === at) : -1;
  if (typeof at === "string" && i < 0) return;
  const was = here;
  here = i;
  const o = i < was ? origins[i + 1] : undefined;
  if (o) returnTo(o);
}

function remember(o: Omit<Origin, "token">): void {
  if (!listening) {
    window.addEventListener("popstate", onPop);
    listening = true;
  }
  const token = `ask-${++seq}`;
  const s = stateOf();
  const top = origins[here];
  const chained = top !== undefined && s[ASK_MARK] === top.token;
  const next = { ...o, token };
  delete s[BACK_MARK];
  try {
    if (chained && !top.home) {
      window.history.replaceState({ ...s, [ASK_MARK]: token }, "");
      origins = [...origins.slice(0, here), next];
    } else {
      window.history.pushState({ ...s, [ASK_MARK]: token }, "");
      origins = chained ? [...origins.slice(0, here + 1), next] : [next];
      here = origins.length - 1;
    }
  } catch {
    origins = [];
    here = -1;
  }
}

function originOf(from: HTMLElement | null, ask: string, reveal: RevealPane, host: PaneNavHost | null, wb: WorkbenchController | null): Omit<Origin, "token"> | null {
  const root = from?.closest<HTMLElement>("[data-pane], [data-ask-home]");
  const home = root?.dataset.askHome;
  const pane = home ?? root?.dataset.pane;
  if (!from || !root || !pane) return null;
  const scope = home ? `[data-ask-home="${home}"]` : `[data-pane="${pane}"]`;
  const row = from.closest<HTMLElement>("[data-key]");
  const tab = root.dataset.askTab;
  const show = home ? reveal : (host?.reveal ?? reveal);
  const restore: RevealPane = tab ? (id) => show(host?.owns(tab) ? tab : id) : show;
  return { pane, scope, home: !!(home || tab), ask, row: row && root.contains(row) ? (row.dataset.key ?? null) : null, el: from, root, reveal: restore, max: wb?.isMaximized(pane) ? wb : null };
}

export function useAskJump(say?: (text: string) => void): (card: PlacedCard, from: HTMLElement | null) => void {
  const reveal = useRevealPane();
  const host = useContext(PaneNavHostContext);
  const wb = useContext(WorkbenchContext);
  const filter = useBoardFilter();
  return useCallback(
    (card: PlacedCard, from: HTMLElement | null) => {
      if (!filter.card(card)) {
        say?.(`The filter hides the ${askWord(card)} for ${card.label ?? card.id} in Needs you. Clear the filter to answer it.`);
        const clear = [...document.querySelectorAll<HTMLElement>(".fbar .fb-clear, .phone-search")];
        clear.find((el) => !el.closest("dialog:not([open])"))?.focus();
        return;
      }
      const o = originOf(from, from?.dataset.requestKey ?? card.id, reveal, host, wb);
      if (o && o.pane !== "needs") remember(o);
      const key = cardKey(card);
      reveal("needs");
      let left = JUMP_FRAMES;
      const seek = () => {
        const el = [...document.querySelectorAll<HTMLElement>(`[data-pane="needs"] [data-card]`)].find((x) => x.dataset.card === card.id && x.closest<HTMLElement>("[data-key]")?.dataset.key === key);
        if (el && shown(el)) {
          el.scrollIntoView?.({ block: "nearest" });
          el.focus({ preventScroll: true });
        } else if (left-- > 0) {
          const more = [...document.querySelectorAll<HTMLElement>('[data-pane="needs"] [data-reveal]')].find((x) => x.dataset.reveal === card.id);
          const needs = document.querySelector('[data-pane="needs"]');
          (more ?? (needs ? snoozedHeadFor(needs, key) : null) ?? needs?.querySelector<HTMLElement>(".nc-new") ?? (needs ? showAllFor(needs, key) : null))?.click();
          requestAnimationFrame(seek);
        } else say?.(`${card.id} is no longer waiting in Needs you.`);
      };
      requestAnimationFrame(seek);
    },
    [reveal, say, wb, filter, host],
  );
}

export const RUN_ASK = "run:";

export function useRunOrigin(): (run: string, from: HTMLElement | null) => void {
  const reveal = useRevealPane();
  const host = useContext(PaneNavHostContext);
  const wb = useContext(WorkbenchContext);
  return useCallback(
    (run: string, from: HTMLElement | null) => {
      const o = originOf(from, `${RUN_ASK}${run}`, reveal, host, wb);
      if (o && o.pane !== "runs") remember(o);
    },
    [reveal, wb, host],
  );
}

export function useRunJump(say?: (text: string) => void): (run: string, from: HTMLElement | null) => void {
  const reveal = useRevealPane();
  const mark = useRunOrigin();
  return useCallback(
    (run: string, from: HTMLElement | null) => {
      mark(run, from);
      reveal("runs");
      let left = JUMP_FRAMES;
      const seek = () => {
        const row = document.querySelector<HTMLElement>(`[data-pane="runs"] [data-run="${CSS.escape(run)}"]`);
        if (row && shown(row)) {
          row.scrollIntoView?.({ block: "nearest" });
          focusFirst(row.querySelector<HTMLElement>('[data-act="resume"], [data-act="cancel"]:not([data-quiet])') ?? row.querySelector<HTMLElement>(".run-t a, [data-act]"), row.querySelector<HTMLElement>("a, button"));
        } else if (left-- > 0) {
          document.querySelector<HTMLElement>('[data-pane="runs"] [data-act="history"][aria-expanded="false"]')?.click();
          requestAnimationFrame(seek);
        } else say?.(`Run ${run} is no longer listed in Flow runs.`);
      };
      requestAnimationFrame(seek);
    },
    [reveal, say, mark],
  );
}

function pendingChoice(card: PlacedCard) {
  const choices = card.options ?? [];
  if (card.exception || card.escalation || card.loosePr || choices.length !== 2) return null;
  if (askTone(card) === "fail" && choices.includes("retry") && choices.includes("drop")) return "Retry or drop?";
  if (isMergeGate(card) && choices.includes("merge") && choices.includes("hold")) return "Merge or hold?";
  return null;
}

const SHORT_CHOICE = 14;
const MERGE_ASK: Readonly<Record<string, string>> = { pending: "Merge early?", failing: "Merge anyway?" };

function briefChoice(card: PlacedCard, pr: TreePr | null | undefined): string | null {
  const tone = askTone(card);
  if (tone === "report") return null;
  const full = pendingChoice(card);
  if (full === "Merge or hold?") return MERGE_ASK[pr?.readiness?.checks ?? ""] ?? "Merge?";
  if (full) return full.replace(/ or .*/, "?");
  const [a, b, more] = card.options ?? [];
  const pair = a && b && !more && !card.exception && !card.escalation && !card.loosePr ? `${a} or ${b}?` : "";
  return pair && pair.length <= SHORT_CHOICE ? pair.charAt(0).toUpperCase() + pair.slice(1) : tone === "fail" ? "Unblock" : "Decide";
}

export function AskLink({
  card,
  target,
  text,
  className,
  jump,
  changed = false,
  showChoice = false,
  brief = false,
  pr,
}: {
  card: PlacedCard;
  changed?: boolean;
  showChoice?: boolean;
  brief?: boolean;
  pr?: TreePr | null;
  target: string;
  text?: string;
  className?: string;
  jump: (card: PlacedCard, from: HTMLElement | null) => void;
}) {
  const word = askWord(card);
  const choice = brief ? briefChoice(card, pr) : showChoice ? pendingChoice(card) : null;
  const click = (e: MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    if (!changed) jump(card, e.currentTarget);
  };
  return (
    <button
      type="button"
      className={`ask-link${className ? ` ${className}` : ""}`}
      data-ask={card.id}
      data-tone={askTone(card)}
      aria-disabled={changed || undefined}
      aria-label={changed ? undefined : `${choice ? choice + " " : ""}View the ${word} for ${target} in Needs you`}
      title={changed ? undefined : choice ? "Open the decision in Needs you" : "Answer it in Needs you"}
      onClick={click}
    >
      {changed ? "Request changed" : choice ?? text ?? `View ${word}`}
    </button>
  );
}
