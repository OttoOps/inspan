import { useCallback, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { Glide } from "../layout/glide";
import "../layout/peek.css";
import { useSlotRoom } from "../layout/paneSlot";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { forgeTag } from "../forge";
import { tallied, type PaneSummary } from "../layout/registry";
import { Icon } from "../layout/icons";
import { focusStop } from "../layout/rowNav";
import { ShortName, TaskTitle } from "../layout/TaskTitle";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { AskLink, useAskJump } from "./AskLink";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { pinStyle, useHeldHeights, usePaneHold, type HeldHeights } from "./liveEdge";
import { noteOf } from "./issues";
import { Checks, Fact, Journey, Story, StoryToggle } from "./Journey";
import { prChecks, prStage, stageWord } from "./journey";
import { Mark } from "./Mark";
import { usePaneMemory } from "./memory";
import { age, safeUrl } from "./needs";
import { buildingTogether, loosePrs, prBadge, prCount, prFamily, prIdentity, prKeys, prParent, prTally, prTitle, prView, sharedParts, usualState, workerCount, PR_FILTERS, type PrFilter, type PrGroup, type PrRow, type PrView } from "./prs";
import { ctlItem, linkItem } from "./rowItems";
import { titleOf } from "./tickets";
import { taskTitle } from "./glanceBrief";
import { projectsOf } from "./projects";
import { useShownDispatch, type ShownDispatch } from "./useDispatch";
import { useBoard } from "../store/react";
import { CalmPlate, useClearFilterAction } from "./Calm";
import { isBoardVirgin, offlineStamp } from "./calm";
import "./prs.css";

const FILTER_WORD: Record<PrFilter, string> = { active: "Active", merged: "Merged", all: "All" };
const SHORT_DOCK = 260;
const NO_FOLDS: ReadonlyMap<string, { open: boolean; att: boolean }> = new Map();
const NO_STORIES: ReadonlySet<string> = new Set();

type Folds = typeof NO_FOLDS;
interface Spot {
  news: boolean;
  key: string | null;
  group: string | null;
}

interface Stand {
  text: string;
  h: number;
}

type Slot = { key: string; r: PrRow } | { key: string; gone: Stand };
type HeldGroup = PrGroup & { slots: Slot[]; above?: boolean };

interface Frame {
  shape: string;
  counts: PrView["counts"];
  workers: number;
  groups: PrGroup[];
}

const NO_FRAME: readonly PrGroup[] = [];
const attentive = (r: PrRow) => r.s.kind === "gate" || r.s.kind === "blocked";
const liveGroup = (g: PrGroup): HeldGroup => ({ ...g, slots: g.rows.map((r) => ({ key: r.key, r })) });

const shownEl = (el: Element | null): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);

function shownPrs(view: ShownDispatch, mode: PrFilter): PrView {
  const { d, shown, board, filter } = view;
  const loose = loosePrs(board.loosePrs);
  const v = prView(d, shown.attention.due, mode, filter.on ? { keep: filter.pr, order: shown, loose } : { loose });
  if (mode === "active" && !filter.on && v.groups.filter(g => g.attention).length === 1) {
    v.groups.sort((a, b) => Number(b.attention) - Number(a.attention));
  }
  return v;
}

export function prMenu(row: HTMLElement): MenuSpec | null {
  const badge = row.querySelector(".pr-b")?.textContent;
  return {
    label: `Actions for ${badge || "pull request"}`,
    items: [
      ctlItem(row, "button.pr-t", "Inspect", "inspect"),
      ctlItem(row, ".pr-open", row.hasAttribute("data-open") ? "Fold the story" : "Unfold the story", "story"),
      badge ? linkItem(row, ".pr-b a", `Open ${badge}`, false, "open") : null,
    ],
  };
}

function targetOf(r: PrRow): InspectTarget | null {
  return r.t.thread ? { kind: "ticket", key: r.t.thread, worker: r.w ? (r.w.thread ?? r.w.label ?? null) : null, pr: r.pr?.url ?? null } : null;
}

function Badge({ text }: { text: string }) {
  const at = Math.max(text.lastIndexOf(" "), text.lastIndexOf("/")) + 1;
  return text.startsWith("WIP") || !at ? text : <><span className="sr">{text.slice(0, at)}</span>{text.slice(at)}</>;
}

type Jump = (card: PlacedCard, from: HTMLElement | null) => void;

interface Stories {
  open: (key: string) => boolean;
  flip: (key: string, name: string) => void;
}

function Row({ r, now, jump, pin, usual, member, project, stories, part, threaded }: { project?: PrGroup; r: PrRow; now: number; jump: Jump; pin: HeldHeights["pin"]; usual: boolean; member: boolean; stories: Stories; part?: string; threaded?: boolean }) {
  const { current, inspect } = useInspector();
  const sid = useId();
  const target = targetOf(r);
  const badge = prBadge(r);
  const tag = r.pr ? forgeTag(r.pr.url) : "";
  const title = prTitle(r);
  const name = member ? r.w?.label || title : title;
  const full = member && name !== title ? `${name}, ${title}` : part ? `${title} (${part})` : title;
  const parent = prParent(r, part);
  const pt = titleOf(r.t);
  const subject = pt && title !== pt ? pt : undefined;
  const src = r.w ?? r.t;
  const at = r.s.card?.at ?? (src.upAt && Date.parse(src.upAt) ? src.upAt : null);
  const url = r.pr ? safeUrl(r.pr.url) : null;
  const sopen = stories.open(r.key);
  const pinned = pin(r.key, sopen);
  const stage = prStage(r);
  const checks = prChecks(r.pr);
  const note = noteOf(r.t);
  const said = r.s.word === "ready" && !r.s.card && r.pr?.readiness?.checks === "passing" ? "CI passed" : r.pr || r.s.mark !== "need" ? cap(r.s.word) : stageWord(stage);
  const open = (from: HTMLElement) => {
    if (target) inspect(target, from);
  };
  const flip = () => stories.flip(r.key, `${badge}${tag}`);
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || el.closest(".story, input, textarea")) return;
    if ((e.key === "ArrowRight" && !sopen) || (e.key === "ArrowLeft" && sopen)) {
      e.preventDefault();
      flip();
    }
  };
  return (
    <div
      role="listitem"
      className="pr-row"
      data-fit-row=""
      data-key={r.key}
      data-kind={r.s.kind}
      data-priority={project?.id}
      data-member={member ? "" : undefined}
      data-sibling={threaded ? "" : undefined}
      data-qualified={r.pr && badge.includes("/") ? "" : undefined}
      data-thread={r.t.thread ?? undefined}
      data-track-worker={r.w?.thread ?? undefined}
      data-track-ask={r.s.card?.id}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      data-pinned={pinned ? "" : undefined}
      data-usual={usual ? "" : undefined}
      data-open={sopen ? "" : undefined}
      style={pinStyle(pinned)}
      aria-label={`${badge}${tag}: ${full}, ${r.s.word}, of ${parent}${project ? `, ${project.name}` : ""}`}
      aria-description={subject}
      onClick={(e) => {
        const t = e.target as HTMLElement;
        if (e.defaultPrevented || e.button !== 0 || t.closest("a, button, .story")) return;
        flip();
      }}
      onKeyDown={keys}
    >
      <div className="pr-1">
        <span className="pr-b num">
          {url ? (
            <a href={url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${badge}${tag}`}>
              <Badge text={badge} />
            </a>
          ) : (
            badge
          )}
        </span>
        <span className="pr-tt">
          {target ? (
            <button type="button" className="pr-t" aria-label={`Inspect ${badge}${tag}: ${full}`} onClick={(e) => open(e.currentTarget)}>
              {threaded ? (
                <>
                  <span className="pr-sib-arrow" aria-hidden="true">└</span>
                  <span className="sr">{title} </span>
                  <span className="pr-part">{part}</span>
                </>
              ) : member ? (
                name
              ) : (
                <TaskTitle text={title} />
              )}
            </button>
          ) : (
            <span className="pr-t">
              {threaded ? (
                <>
                  <span className="pr-sib-arrow" aria-hidden="true">└</span>
                  <span className="sr">{title} </span>
                  <span className="pr-part">{part}</span>
                </>
              ) : taskTitle(title) === title ? (
                title
              ) : (
                <>
                  <span className="sr">{title}</span>
                  <span aria-hidden="true">{taskTitle(title)}</span>
                </>
              )}
            </span>
          )}
          <span className="pr-meta">
            {part && !threaded ? <span className="pr-part num">{part}</span> : null}
            <span className="pr-p" title={[r.t.issue ?? r.t.label, subject, project?.name].filter(Boolean).join(" · ")} data-said={!project && badge.endsWith(parent) ? "" : undefined}>
              {parent}
            </span>
          </span>
        </span>
        {r.pr || !r.s.card ? (
          <span className="pr-v" title={usual ? cap(r.s.word) : undefined}>
            <Mark state={r.s.mark} word={cap(r.s.word)} pill />
          </span>
        ) : null}
      </div>
      <div className="pr-2">
        {r.s.card ? <AskLink card={r.s.card} target={`${badge}${tag}`} jump={jump} className="pr-ask" brief pr={r.pr} /> : null}
        <Journey at={stage} tone={r.s.mark} />
        <span className="pr-when">
          <span className={`pr-stage s-${r.s.mark}`} aria-hidden="true">{said}</span>
          <span className="pr-age num" title={at ?? r.s.card?.atLocal ?? src.lastUp ?? undefined}>
            {at ? age(at, now) : (r.s.card?.atLocal ?? src.lastUp ?? "")}
          </span>
        </span>
        <StoryToggle className="pr-open" open={sopen} id={sid} name={`${badge}${tag}`} onToggle={flip} />
      </div>
      <Story id={sid} open={sopen}>
        <Fact name="Stage">
          <b>{stageWord(stage)}</b>
          <Checks list={checks} />
          {r.pr?.head ? <span className="pr-head">{r.pr.head.slice(0, 7)}</span> : null}
        </Fact>
        {subject || project || r.w?.label ? (
          <Fact name="Ticket">
            {subject ? <b className="pr-parent-name">{subject}</b> : null}
            {project ? <span className="pr-project">{project.name}</span> : null}
            {r.w?.label ? <span>{r.w.label}</span> : null}
          </Fact>
        ) : null}
        {note ? (
          <Fact name="Latest">
            <span className="story-said">{note}</span>
          </Fact>
        ) : null}
        <Fact name="Do">
          <span className="pr-do">
            {target ? (
              <button type="button" className="story-go pr-inspect" aria-label={`Open ${badge}${tag} in the inspector`} onClick={(e) => open(e.currentTarget)}>
                Inspect
              </button>
            ) : null}
          </span>
        </Fact>
      </Story>
    </div>
  );
}

const idOf = (key: string) => (key.startsWith("pr:") ? prIdentity(key.slice(3)) : key);
const prId = (r: PrRow) => idOf(r.key);

function goneText(old: PrRow, v: PrView): string {
  const name = `${prBadge(old)}${old.pr ? forgeTag(old.pr.url) : ""}`;
  const now = v.all.find((r) => prId(r) === prId(old));
  return now?.merged ? `${name} merged` : now?.closed ? `${name} closed` : `${name} left PRs in progress`;
}

function heldGroups(v: PrView, frame: readonly PrGroup[], gone: Map<string, Stand>, height: (key: string) => number): { groups: HeldGroup[]; held: string[] } {
  const byId = new Map(v.shown.map((r) => [prId(r), r]));
  const fresh = new Map(v.groups.map((g) => [g.id, g]));
  const kept = new Set<string>();
  const groups = frame.flatMap((pg) => {
    const slots = pg.rows.flatMap((old): Slot[] => {
      const r = byId.get(prId(old));
      if (r && !gone.has(old.key)) {
        kept.add(r.key);
        return [{ key: r.key, r }];
      }
      let g = gone.get(old.key);
      if (!g) {
        g = { text: goneText(old, v), h: height(old.key) };
        gone.set(old.key, g);
      }
      return [{ key: old.key, gone: g }];
    });
    if (!slots.length) return [];
    const rows = slots.flatMap((x) => ("r" in x ? [x.r] : []));
    return [{ ...(fresh.get(pg.id) ?? pg), rows, attention: rows.some(attentive), slots }];
  });
  return { groups, held: v.groups.flatMap((g) => g.rows.filter((r) => !kept.has(r.key)).map((r) => r.key)) };
}

function priorities(frame: PrGroup[] | null): PrRow[] {
  if (!frame || frame.filter((g) => g.attention).length < 2) return [];
  const rank = (r: PrRow) => r.s.kind === "blocked" || r.s.mark === "alert" ? 0 : r.s.mark === "pr-green" ? 1 : 2;
  const lead = new Map<string, number>();
  for (const r of frame.flatMap((g) => g.rows.filter(attentive))) lead.set(prFamily(r), Math.min(lead.get(prFamily(r)) ?? Infinity, rank(r)));
  const rows = frame.flatMap((g) => g.rows.filter((r) => attentive(r) || (!!r.pr && lead.has(prFamily(r)))));
  return rows.sort((a, b) => lead.get(prFamily(a))! - lead.get(prFamily(b))!);
}

function byPriority(groups: HeldGroup[], frame: PrGroup[] | null) {
  const first: { slot: Slot; group: PrGroup }[] = [];
  const order = new Map(priorities(frame).map((r, i) => [prId(r), i]));
  if (!order.size) return { first, rest: groups };
  const rest: HeldGroup[] = [];
  for (const g of groups) {
    const slots: Slot[] = [];
    for (const slot of g.slots) {
      const index = order.get(idOf(slot.key));
      if (index === undefined) slots.push(slot);
      else first[index] = { slot, group: g };
    }
    if (slots.length === g.slots.length) rest.push(g);
    else if (slots.length) rest.push({ ...g, slots, above: true, rows: slots.flatMap((s) => "r" in s ? [s.r] : []) });
  }
  return { first, rest };
}

function GoneLine({ k, s }: { k: string; s: Stand }) {
  return (
    <div role="listitem" className="pr-gone" data-key={k} data-gone="" data-fit-row="" style={s.h ? { minHeight: s.h } : undefined}>
      {s.text}
    </div>
  );
}

function Group({ g, name, open, onToggle, now, jump, pin, stories, parts }: { parts: ReadonlyMap<string, string>; g: HeldGroup; name: string | undefined; open: boolean; onToggle: () => void; now: number; jump: Jump; pin: HeldHeights["pin"]; stories: Stories }) {
  const id = useId();
  const besides = (tally: string) => (g.above ? tally.replace(/^0 PRs · /, "").replace(/^(\d+) PR/, "$1 more PR") : tally);
  const tally = besides(prTally(g.rows));
  const team = buildingTogether(g.rows);
  const summary = team ?? (!open && g.rows.length === 1 ? g.rows[0] : null);
  const shown = open ? besides(prTally(g.rows, true)) : tally;
  const keys = open ? "" : team ? `${prBadge(team)}, ${prTitle(team)}, ${prParent(team)}` : prKeys(g.rows);
  const usual = open && !team ? usualState(g.rows) : null;
  const usualMark = g.rows.find((r) => r.s.word === usual?.word)?.s.mark;
  return (
    <div role="listitem" className="pr-group" data-group={g.id} data-kind={g.kind} data-attention={g.attention ? "" : undefined}>
      <button
        type="button"
        className="pr-hd peeks"
        data-summary={summary ? "" : undefined} data-crew-thread={team?.t.thread}
        data-fit-row="head"
        aria-expanded={open}
        aria-controls={id}
        aria-label={`${g.name}, ${tally}${open ? "" : `, collapsed: ${keys}`}`}
        onClick={onToggle}
      >
        <span className="pr-chev" aria-hidden="true">
          <Icon name="chevron" small />
        </span>
        <span className="pr-hd-l">
          <span className="pr-hd-t">
            <ShortName full={g.name} short={name ?? g.name} />
          </span>
          {g.sub ? <span className="pr-hd-sub">{g.sub}</span> : null}
          {keys && !summary ? <span className="pr-hd-keys">{keys}</span> : null}
        </span>
        <span className="pr-hd-r num">
          {team ? <Mark state={team.s.mark} word={`${workerCount(g.rows.length)} building`} /> : shown}
          {usualMark ? (
            <span className="pr-hd-u" aria-hidden="true">
              <Mark state={usualMark} word={`${usual?.n === g.rows.length ? "all" : usual?.n} ${usual?.word.toLowerCase()}`} />
            </span>
          ) : null}
        </span>
        {summary ? (
          <span className="pr-summary peek">
            <b>{prBadge(summary)}</b>
            <span>{prParent(summary)}</span>
            {team ? <span>0 PRs</span> : null}
            <span>{taskTitle(prTitle(summary))}</span>
          </span>
        ) : null}
      </button>
      <div role="list" id={id} aria-label={`${g.name} pull requests`} hidden={!open}>
        {g.slots.map((x, i) => {
          if (!("r" in x)) return <GoneLine key={`gone:${x.key}`} k={x.key} s={x.gone} />;
          const above = g.slots[i - 1];
          const part = team ? undefined : parts.get(x.r.key);
          const threaded = !!part && !!above && "r" in above && parts.has(above.r.key) && prFamily(above.r) === prFamily(x.r) && prTitle(above.r) === prTitle(x.r);
          return (
            <Row
              key={idOf(x.key)}
              r={x.r}
              now={now}
              jump={jump}
              pin={pin}
              stories={stories}
              member={!!team}
              usual={x.r.s.word === usual?.word && !attentive(x.r)}
              part={part}
              threaded={threaded}
            />
          );
        })}
      </div>
    </div>
  );
}

export function PrsInProgress() {
  const now = useNow(AGE_TICK_MS);
  const view = useShownDispatch(now);
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const flowData = useBoard((s) => s.flow.data);
  const clearFilter = useClearFilterAction();
  const projects = view && projectsOf(view);
  const [mode, setMode] = usePaneMemory<PrFilter>("prs:filter", "active");
  const [folds, setFolds] = usePaneMemory<Folds>("prs:folds", NO_FOLDS);
  const [said, setSaid] = useState("");
  const [sopen, setSopen] = usePaneMemory("prs:story", NO_STORIES);
  const pane = useRef<HTMLDivElement>(null);
  const spot = useRef<Spot | null>(null);
  const toward = useRef<Element | null>(null);
  const v = useMemo(() => (view ? shownPrs(view, mode) : null), [view, mode]);
  const [short, setShort] = useState(false);
  const loaded = v !== null;
  const [menuOn, menu] = useRowMenu(".pr-row", prMenu);
  const jump = useAskJump(setSaid);
  const hold = usePaneHold<HTMLDivElement, HTMLDivElement, HTMLElement>(false);
  const { slot, extra, below, newsRef } = useSlotRoom(pane, hold.held);
  const holdRef = hold.body.ref;
  const chromeRef = hold.also.ref;
  const paneRef = useCallback(
    (el: HTMLDivElement | null) => {
      pane.current = el;
      chromeRef(el?.closest<HTMLElement>(".pane") ?? null);
      holdRef(el);
    },
    [holdRef, chromeRef],
  );
  const { onPointerEnter, onPointerLeave, onPointerDown, onPointerOver } = hold.body;
  const frame = useRef<Frame | null>(null);
  const gone = useRef(new Map<string, Stand>());
  const wasOpen = useRef(new Map<string, boolean>());
  const land = useRef<string | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);

  const shape = `${mode}|${view?.filter.sig ?? ""}`;
  const was = frame.current?.shape === shape ? frame.current.groups : null;
  const still = !!v && !!was && hold.held;
  const height = (key: string) => [...(hold.list.el()?.querySelectorAll<HTMLElement>(".pr-row") ?? [])].find((r) => idOf(r.dataset.key ?? "") === idOf(key))?.offsetHeight ?? 0;
  let groups: HeldGroup[] = [];
  let held: string[] = [];
  if (v && still) ({ groups, held } = heldGroups(v, was ?? NO_FRAME, gone.current, height));
  else {
    gone.current.clear();
    if (v) {
      groups = v.groups.map(liveGroup);
      frame.current = { shape, groups: v.groups, counts: v.counts, workers: v.workers };
    }
  }
  if (!was) wasOpen.current.clear();
  const pins = useHeldHeights(still, hold.list.el, ".pr-row", ".pr-t", idOf);

  useLayoutEffect(() => {
    const k = land.current;
    if (!k) return;
    land.current = null;
    const el = [...(hold.list.el()?.querySelectorAll<HTMLElement>(".pr-row") ?? [])].find((r) => r.dataset.key === k);
    const to = !el ? null : el.closest("[hidden]") ? el.closest<HTMLElement>("[data-group]")?.querySelector<HTMLElement>(".pr-hd") : el;
    if (to) focusStop(to);
  });

  useLayoutEffect(() => {
    const body = pane.current?.parentElement;
    if (!body) return;
    const measure = () => {
      if (body.isConnected) setShort(body.clientHeight < SHORT_DOCK);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(body);
    return () => ro.disconnect();
  }, [loaded]);

  useLayoutEffect(() => {
    const was = spot.current;
    const root = pane.current;
    const a = document.activeElement;
    if (!was || !root || (a && a !== document.body && !(root.contains(a) && !shownEl(a)))) return;
    if (shownEl(toward.current)) return;
    const pick = (sel: string) => {
      const el = (root.closest(".pane") ?? root).querySelector(sel);
      return shownEl(el) ? el : null;
    };
    const row = was.key ? [...root.querySelectorAll<HTMLElement>(".pr-row")].find((r) => r.dataset.key === was.key && shownEl(r)) : undefined;
    const group = was.group ? [...root.querySelectorAll<HTMLElement>("[data-group]")].find((g) => g.dataset.group === was.group) : undefined;
    const news = was.news ? pick(".pr-new") : null;
    const next =
      news ??
      row?.querySelector<HTMLElement>(".pr-t, a") ??
      group?.querySelector<HTMLElement>(".pr-hd") ??
      pick(".pr-hd") ??
      pick(".pr-seg-btn[aria-pressed='true']");
    if (next && next !== a) next.focus({ preventScroll: hold.held && next !== news });
  });

  if (!v || !view) return <p className="pane-note">Loading the board.</p>;
  const { filter } = view;
  const prioritize = mode === "active" && !filter.on;
  const parts = sharedParts(groups.flatMap((g) => g.rows));
  const { first, rest } = byPriority(groups, prioritize ? frame.current?.groups ?? null : null);
  const top = new Set(first.map(({ slot }) => idOf(slot.key)));
  const other = first.length && frame.current ? frame.current.groups.flatMap((g) => g.rows.filter((r) => !top.has(prId(r)))) : [];
  const foldKey = (g: PrGroup) => `${mode}${filter.on ? `?${filter.sig}` : ""}:${g.id}`;

  const track = (e: FocusEvent<HTMLDivElement>) => {
    toward.current = null;
    const t = e.target as HTMLElement;
    spot.current = {
      news: t.matches(".pr-new"),
      key: t.closest<HTMLElement>(".pr-row")?.dataset.key ?? null,
      group: t.closest<HTMLElement>("[data-group]")?.dataset.group ?? null,
    };
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget as Node | null;
    toward.current = to && e.currentTarget.contains(to) ? (to as Element) : null;
    if (to ? !e.currentTarget.contains(to) : shownEl(e.target)) spot.current = null;
  };

  const settled = (g: PrGroup) => {
    const o = folds.get(foldKey(g));
    return o && o.att === g.attention ? o.open : mode !== "active" || !g.quiet || filter.on;
  };
  const isOpen = (g: PrGroup) => (still ? wasOpen.current.get(g.id) : undefined) ?? settled(g);
  wasOpen.current = new Map(groups.map((g) => [g.id, isOpen(g)]));
  const showHeld = () => {
    const lead = prioritize ? priorities(v.groups).find((r) => held.includes(r.key)) : null;
    land.current = lead?.key ?? held[0] ?? null;
    const to = v.groups.find((g) => g.rows.some((r) => r.key === land.current));
    if (to && !settled(to)) setFolds(new Map(folds).set(foldKey(to), { open: true, att: to.attention }));
    frame.current = null;
    hold.list.toTop();
    setSaid(`Showing ${held.length} new in PRs in progress.`);
    bump();
  };
  const toggle = (g: PrGroup) => {
    const was = isOpen(g);
    wasOpen.current.set(g.id, !was);
    setFolds(new Map(folds).set(foldKey(g), { open: !was, att: g.attention }));
    setSaid(`${g.name} ${was ? "collapsed" : "expanded"}.`);
  };
  const stories: Stories = {
    open: (key) => sopen.has(idOf(key)),
    flip: (key, name) => {
      const k = idOf(key);
      const next = new Set(sopen);
      const was = next.delete(k);
      if (!was) next.add(k);
      setSopen(next);
      setSaid(`${name} ${was ? "folded" : "unfolded"}.`);
    },
  };
  const empty =
    filter.on && mode === "active" && v.counts.merged
      ? `No active pull requests match the filter, but ${v.counts.merged === 1 ? "a merged one does" : "merged ones do"}.`
      : filter.on
      ? "No pull requests match the filter."
      : mode === "merged"
        ? "No merged pull requests on open tickets."
        : v.all.length
          ? "No pull requests in this filter."
          : "No pull requests in progress.";

  const fresh = held.length ? (
    <button ref={newsRef} type="button" className="pr-new" aria-label={`Show ${held.length} new in PRs in progress`} onClick={showHeld}>
      {held.length} new
    </button>
  ) : null;
  const { counts, workers } = frame.current ?? v;
  const breakdown = (f: PrFilter) => prCount(counts[f] + (f === "merged" ? 0 : workers), f === "merged" ? 0 : workers, true);
  const seg = (
    <div className="pr-seg" data-idle={mode === "active" && !filter.on && !counts.all && !groups.length && !held.length ? "" : undefined} role="group" aria-label="Which pull requests">
      {PR_FILTERS.map((f) => (
        <button
          key={f}
          type="button"
          className="pr-seg-btn"
          aria-pressed={mode === f}
          aria-label={`${FILTER_WORD[f]}, ${breakdown(f)}`}
          data-zero={f === "merged" && counts.merged === 0 ? "" : undefined}
          title={f === "merged" ? "Merged pull requests on open tickets" : workers ? breakdown(f) : undefined}
          onClick={() => setMode(f)}
        >
          {FILTER_WORD[f]}
          {f === mode || (f === "merged" && counts.merged === 0) || (f === "all" && counts.all === counts[mode]) ? null : <span className="pr-seg-n num">{counts[f]}</span>}
        </button>
      ))}
    </div>
  );
  return (
    <div
      ref={paneRef}
      className="pr-pane" data-motion-held={hold.held ? "" : undefined}
      data-fit=""
      data-filter={mode}
      data-short={short ? "" : undefined}
      data-news-below={below ? "" : undefined}
      onFocus={track}
      onBlur={untrack}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
      onPointerDown={onPointerDown}
      onPointerOver={onPointerOver}
    >
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {slot ? (
        createPortal(
          <div className="pr-ctl">
            {extra ? fresh : null}
            {seg}
          </div>,
          slot,
        )
      ) : (
        <div className="pr-ctl">{seg}</div>
      )}
      {groups.length ? (
        <div
          ref={hold.list.ref}
          className="pr-list"
          data-keep-scroll="list"
          role="list"
          aria-label="Pull requests"
          {...menuOn}
          onClickCapture={(e) => {
            pins.free(e);
            menuOn.onClickCapture(e);
          }}
          onFocusCapture={pins.reveal}
        >
          {first.map(({ slot, group }) =>
            "r" in slot ? (
              <Row key={idOf(slot.key)} r={slot.r} project={group} now={now} jump={jump} pin={pins.pin} stories={stories} member={false} usual={false} part={parts.get(slot.r.key)} />
            ) : (
              <GoneLine key={`gone:${slot.key}`} k={slot.key} s={slot.gone} />
            ),
          )}
          {other.length ? (
            <div role="presentation" className="pr-rest">
              {other.every((r) => r.pr) ? `${other.length} more ${other.length === 1 ? "PR" : "PRs"} by project` : `By project · ${prTally(other, true)}`}
            </div>
          ) : null}
          {rest.map((g) => (
            <Group key={g.id} g={g} name={projects?.get(g.id)?.short} open={isOpen(g)} onToggle={() => toggle(g)} now={now} jump={jump} pin={pins.pin} stories={stories} parts={parts} />
          ))}
        </div>
      ) : offline && !(filter.on && v.totalPrs) ? (
        <CalmPlate
          kind="offline"
          size="inline"
          className="pr-empty"
          title="Offline. Pull requests unconfirmed."
          meta={offlineStamp(lastLiveAt)}
          fitRow
        />
      ) : filter.on ? (
        <CalmPlate
          kind="filtered"
          size="compact"
          className="pr-empty"
          title={empty}
          meta={v.totalPrs && !(mode === "active" && v.counts.merged) ? `${v.totalPrs} hidden` : undefined}
          action={mode === "active" && v.counts.merged ? { label: "Show merged", count: v.counts.merged, onClick: () => setMode("merged") } : clearFilter}
          secondary={mode === "active" && v.counts.merged && clearFilter ? (
            <button type="button" className="cm-btn" onClick={(e) => clearFilter.onClick(e.currentTarget)}>
              {clearFilter.label}
            </button>
          ) : null}
          fitRow
        />
      ) : mode === "active" && isBoardVirgin(view.board, flowData) ? (
        <p className="pr-virgin" data-fit-row="">
          Open PRs, checks and merge readiness.
        </p>
      ) : (
        <CalmPlate
          kind="empty"
          size="inline"
          icon="prs"
          className="pr-empty"
          title={empty}
          detail={
            mode === "merged"
              ? undefined
              : view.d.open.length
                ? `${view.d.open.length} open ${view.d.open.length === 1 ? "ticket" : "tickets"} with no pull request yet.`
                : undefined
          }
          action={mode === "merged" && v.counts.active > 0 ? { label: "Show active", count: v.counts.active, onClick: () => setMode("active") } : null}
          fitRow
        />
      )}
      {extra ? null : fresh}
      {menu}
      <Glide
        root={pane}
        rows=".pr-hd, .pr-row"
        cue=".pr-v .mark"
        push={folds}
        signature={groups.map((g) => `${g.id}:${isOpen(g)}:${g.rows.map((r) => `${r.key}=${r.s.word}`).join()}`).join("\n")}
        paused={still}
      />
    </div>
  );
}

export function usePrsSummary(): PaneSummary {
  const now = useNow(AGE_TICK_MS);
  const view = useShownDispatch(now);
  const [mode] = usePaneMemory<PrFilter>("prs:filter", "active");
  return useMemo(() => {
    if (!view) return { count: null, text: "Loading", urgency: null };
    const v = shownPrs(view, mode);
    const n = view.filter.count(v.counts[mode], v.totalPrs);
    const pick = mode === "active" ? (v.active.length ? "" : "None active") : FILTER_WORD[mode];
    const crew = mode === "merged" || !v.workers ? "" : `${workerCount(v.workers)} building`;
    if (mode === "merged") return { count: n, text: pick, urgency: null };
    const broken = v.active.filter((r) => r.pr && r.s.kind === "blocked");
    const every = (words: readonly string[]) => broken.every((r) => words.includes(r.s.word));
    const told = tallied(n, [
      { tone: "blocker", n: broken.length, word: every(["CI failing", "failing"]) ? "failing" : every(["conflict"]) ? "in conflict" : "to fix" },
      { tone: "gate", n: v.gates, word: v.gates === 1 ? "needs you" : "need you" },
    ], pick);
    return crew ? { ...told, folded: crew } : told;
  }, [view, mode]);
}
