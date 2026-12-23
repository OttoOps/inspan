import { useEffectEvent, useLayoutEffect, useRef } from "react";
import type { BoardState } from "../api/generated/BoardState";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { still, timing } from "../layout/spring";
import { useBoard } from "../store/react";
import { useAttention } from "./attention";
import { WORDS } from "./issues";
import { stageWord, ticketStage } from "./journey";
import { isFail } from "./needs";
import { cardsByThread, rowState, ticketsOf, type RowState } from "./tickets";
import "./journey.css";

interface Stop {
  label: string;
  state: RowState;
  stage: number;
  ask?: string;
}

interface Change {
  thread: string;
  was: Stop;
  now: Stop;
}

const HOP = 220;
const COLOR: Record<RowState, string> = {
  blocked: "--fail", fail: "--fail", run: "--blue-text", launch: "--blue-text", need: "--need",
  done: "--done", pause: "--pause", idle: "--fg-2", wait: "--fg-2",
};

function snapshot(board: BoardState, awake: readonly PlacedCard[], filter: BoardFilter) {
  const cards = cardsByThread(filter.on ? awake.filter(filter.card) : awake);
  const out = new Map<string, Stop>();
  for (const t of ticketsOf(board.tree)) {
    if (!t.thread || t.done || !filter.ticket(t)) continue;
    const asks = cards.get(t.thread) ?? [];
    const ask = asks.find(isFail) ?? asks[0];
    out.set(t.thread, { label: t.label, state: rowState(t, asks), stage: ticketStage(t), ask: ask?.id });
  }
  return out;
}

const broken = (s: Stop) => s.state === "blocked" || s.state === "fail";
const rank = ({ was, now }: Change) => broken(now) ? 0 : broken(was) ? 1 : now.ask ? 2 : was.ask ? 3 : 4;

function lead(before: Map<string, Stop>, next: Map<string, Stop>) {
  let best: Change | undefined;
  for (const [thread, now] of next) {
    const was = before.get(thread);
    if (!was || (was.state === now.state && was.stage === now.stage && was.ask === now.ask)) continue;
    const event = { thread, was, now };
    if (!best || rank(event) < rank(best)) best = event;
  }
  return best;
}

function free(el: Element | null | undefined): el is HTMLElement {
  if (!el || el.closest("[hidden], [data-motion-held], [data-gone], [data-pane]:focus-within, [data-pane]:hover")) return false;
  const rect = el.getClientRects()[0];
  return !!rect && rect.bottom > 0 && rect.top < innerHeight && el.checkVisibility?.({ visibilityProperty: true }) !== false;
}

function caption({ was, now }: Change) {
  const word = (s: Stop) => {
    if (was.state === now.state) return stageWord(s.stage);
    const state = s.state === "blocked" ? "blocked" : WORDS[s.state];
    return state.charAt(0).toUpperCase() + state.slice(1);
  };
  return innerWidth < 500 ? `${now.label} → ${word(now)}` : `${now.label}   ${word(was)} → ${word(now)}`;
}

function across(pip: Element, crew: Element): boolean {
  if (!pip.matches(":only-child") || !pip.closest('.bench[data-preset="stacked-dispatch"]') || document.documentElement.dataset.labels === "on") return false;
  const from = pip.getBoundingClientRect();
  const to = crew.getBoundingClientRect();
  const y = from.top + from.height / 2;
  return from.right < to.left && to.top <= y && y <= to.bottom;
}

const find = (selector: string) => document.querySelector<HTMLElement>(selector);

function play(rail: HTMLDivElement, event: Change) {
  const { thread, now, was } = event;
  const id = CSS.escape(thread);
  const ask = now.ask && now.ask !== was.ask ? CSS.escape(now.ask) : null;
  const pip = find(`.ix-cnt[data-threads~="${id}"]`);
  const issue = pip?.closest<HTMLElement>(".ix-hd") ?? find(`.ix-row[data-thread="${id}"]`);
  const init = ask ? find(`.ini-pane [data-ask="${ask}"]`)?.closest("[data-init], [data-inv]") : null;
  const card = ask
    ? find(`.nc[data-card="${ask}"], .nc-jump[data-jump-card="${ask}"]`)
    : was.ask && !now.ask ? find(".nc-pane .all-clear") : null;
  const pr = ask
    ? find(`.pr-row[data-thread="${id}"][data-track-ask="${ask}"]`)
    : now.state === "run" ? find(`.pr-hd[data-crew-thread="${id}"]`) : null;
  const path = (ask ? [pr, issue, init, card] : [card, issue, pr]).filter(free);
  if (!path.length) return;

  const ink = `var(${COLOR[now.state]})`;
  const side = path.filter(el => el !== pr).map(el => el.matches(".all-clear") ? el.closest(".pane")?.querySelector(".pane-title") ?? el : el);
  const animations: Animation[] = [];
  if (pip && issue && pr && !ask && path.includes(issue) && path.includes(pr) && across(pip, pr)) {
    pip.setAttribute("data-stop", "source");
    pr.setAttribute("data-stop", "crew");
    rail.dataset.toward = "across";
  } else if (side.length > 1 && side.every(el => el.closest('.bench[data-preset="stacked-dispatch"]') && el.getBoundingClientRect().left < 60)) {
    if (ask) side.reverse();
    side.forEach((el, i) => el.setAttribute("data-stop", i === 0 ? "top" : i === side.length - 1 ? "bottom" : "middle"));
    rail.dataset.toward = ask ? "up" : "down";
  }
  if (rail.dataset.toward) {
    rail.style.setProperty("color", ink);
    animations.push(rail.animate([{ opacity: 1 }, { opacity: 0 }], { ...timing("tint"), delay: 1280, fill: "backwards" }));
  }

  const label = issue?.querySelector<HTMLElement>(".ix-hd-l");
  if (issue && path.includes(issue)) {
    if (label && pip && (now.state !== was.state || now.stage !== was.stage)) {
      label.style.setProperty("--change", ink);
      label.dataset.change = caption(event);
      animations.push((pip.querySelector(".mark-ico") ?? pip).animate([{ scale: "1.55" }, { scale: "1" }], { ...timing("move"), delay: HOP }));
    }
    if (!pip && now.stage > was.stage) issue.dataset.advance = String(now.stage - was.stage);
  }
  path.forEach((item, i) => {
    const tint = { backgroundColor: `color-mix(in srgb, ${ink} 14%, var(--surface))` };
    animations.push(item.animate([
      { easing: timing("move").easing },
      { ...tint, offset: .27 },
      { ...tint, offset: .65, easing: timing("tint").easing },
      {},
    ], { delay: i * HOP, duration: 1270 }));
  });

  const controller = new AbortController();
  const stop = () => {
    controller.abort();
    animations.forEach(a => a.cancel());
    side.forEach(el => el.removeAttribute("data-stop"));
    pip?.removeAttribute("data-stop");
    pr?.removeAttribute("data-stop");
    delete rail.dataset.toward;
    issue?.removeAttribute("data-advance");
    label?.removeAttribute("data-change");
    label?.style.removeProperty("--change");
  };
  const opts = { capture: true, signal: controller.signal };
  for (const type of ["scroll", "resize", "pointerdown", "focusin", "visibilitychange"]) window.addEventListener(type, stop, opts);
  for (const item of path) item.closest(".pane")?.addEventListener("pointerenter", stop, { signal: controller.signal });
  window.matchMedia("(prefers-reduced-motion: reduce)").addEventListener?.("change", stop, opts);
  animations.at(-1)!.onfinish = stop;
  return stop;
}

export function WorkChange() {
  const rail = useRef<HTMLDivElement>(null);
  const board = useBoard(s => s.connection === "live" ? s.board : null);
  const awake = useAttention()?.awake;
  const filter = useBoardFilter();
  const read = useEffectEvent(() => board && awake ? snapshot(board, awake, filter) : null);
  const previous = useRef<Map<string, Stop> | null>(null);
  const scope = useRef(filter.sig);
  useLayoutEffect(() => {
    const before = scope.current === filter.sig ? previous.current : null;
    scope.current = filter.sig;
    previous.current = read();
    if (!before || !previous.current || document.hidden || still() || typeof Element.prototype.animate !== "function") return;
    const event = lead(before, previous.current);
    if (!event || (event.was.ask && !event.now.ask && board?.cards.some(c => c.id === event.was.ask))) return;
    let stop: (() => void) | undefined;
    const frame = requestAnimationFrame(() => {
      if (rail.current && !document.hidden && !still()) stop = play(rail.current, event);
    });
    return () => {
      cancelAnimationFrame(frame);
      stop?.();
    };
  }, [board, awake, filter.sig]);
  return <div className="work-rail" ref={rail} aria-hidden="true"><i /><i /><i /></div>;
}
