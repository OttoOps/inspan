import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { flushSync } from "react-dom";
import { GLANCE_PRESET } from "../api/layouts";
import { FilterBar } from "../filter/FilterBar";
import { useFilterController, useFilterState, useHiddenCards } from "../filter/FilterProvider";
import { PhoneTabsContext } from "../layout/context";
import { Icon, type IconName } from "../layout/icons";
import { LEAVING, useLeaving } from "../layout/leaving";
import { TallyMarks } from "../layout/PaneFrame";
import { usePhoneSection } from "../layout/PhoneTabs";
import type { PaneSpec } from "../layout/registry";
import { still, timing } from "../layout/spring";
import { DISPATCH_PANES } from "../panes";
import { useDueCount } from "../panes/attention";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { isFail } from "../panes/needs";
import { usePaneNews } from "../panes/paneNews";
import { projectsOf } from "../panes/projects";
import { useDispatch } from "../panes/useDispatch";
import { useBoard } from "../store/react";
import type { PrefStorage } from "../theme/prefs";
import { singleKey } from "./keys";
import { ViewTabs, type ViewId } from "./views";
import { usePhoneSheets } from "./phoneSheets";
import "./phone.css";

export interface PhoneViews {
  view: ViewId;
  onPick: (id: ViewId) => boolean;
}

type Section = Pick<PaneSpec, "id" | "title" | "short" | "icon" | "useSummary">;
const glance: Section = { id: GLANCE_PRESET, title: "Glance", icon: "overview", useSummary: () => ({ count: null, text: "", urgency: null }) };
const sections: readonly Section[] = [glance, ...DISPATCH_PANES];

function Reading({ icon, tone, n, word }: { icon: IconName; tone?: string; n: number; word: ReactNode }) {
  return (
    <span className="phone-reading num" data-tone={tone}>
      <Icon name={icon} small />
      <b>{n}</b> {word}
    </span>
  );
}

const initiatives = (n: number, state: string) => (
  <>
    <span className="phone-unit">{n === 1 ? "initiative" : "initiatives"}</span> {state}
  </>
);

function Readings() {
  const source = useDispatch(useNow(AGE_TICK_MS));
  if (!source) return null;
  const all = [...projectsOf(source).values()].filter((x) => !x.foot);
  const blocked = all.filter(x => x.state === "blocked" && !x.asks.some(({ card }) => isFail(card))).length;
  const stalled = all.filter(x => x.state === "stalled").length;
  const running = source.board.capacity.activeRunningWorkers;
  const due = source.d.attention.due.length;
  const blockers = source.d.attention.due.filter(isFail).length;
  const asks = due - blockers;
  return (
    <div className="phone-readings" role="group" aria-label="Whole board" aria-description="Blockers and decisions waiting for you, initiatives blocked with no blocker waiting for you or stalled, workers running">
      {blockers ? <Reading icon="blocker" tone="blocked" n={blockers} word={blockers === 1 ? "blocker" : "blockers"} /> : null}
      {asks || !blockers ? <Reading icon={asks ? "gate" : "clear"} tone={asks ? "due" : "clear"} n={asks} word={!blockers ? "due" : asks === 1 ? "decision" : "decisions"} /> : null}
      {blocked ? <Reading icon="blocker" tone="blocked" n={blocked} word={stalled ? "blocked" : initiatives(blocked, "blocked")} /> : null}
      {stalled ? <Reading icon="pause" tone="stalled" n={stalled} word={blocked ? "stalled" : initiatives(stalled, "stalled")} /> : null}
      <Reading icon="resume" tone={running ? "running" : undefined} n={running} word={<>{running === 1 ? "worker" : "workers"} <span className="sr">running</span></>} />
    </div>
  );
}

function PhoneTab({ spec, selected, onSelect }: {
  spec: Section;
  selected: boolean;
  onSelect: () => void;
}) {
  const summary = spec.useSummary();
  const news = usePaneNews(spec.id);
  const count = String(summary.count ?? "");
  const name = [spec.title, count.replace("/", " of "), summary.text, news?.label].filter(Boolean).join(", ");
  return (
    <button
      type="button"
      role="tab"
      id={`phone-tab-${spec.id}`}
      className="phone-tab"
      aria-label={name}
      aria-selected={selected}
      aria-controls={`phone-panel-${spec.id}`}
      tabIndex={selected ? 0 : -1}
      onClick={() => {
        onSelect();
        if (selected) news?.show();
      }}
    >
      <Icon name={spec.icon} />
      <span className="phone-tab-label">{spec.short ?? spec.title}</span>
      <span className="num">{count}</span>
      {summary.tallies?.length ? (
        <span className="phone-detail phone-tallies">
          <TallyMarks tallies={summary.tallies} />
          {[summary.note, news?.label].filter(Boolean).join(" · ")}
        </span>
      ) : (
        <span className="phone-detail" data-tone={summary.urgency}>
          {summary.urgency === "blocker" || summary.urgency === "gate" ? <Icon name={summary.urgency} small /> : null}
          {[summary.text, news?.label].filter(Boolean).join(" · ")}
        </span>
      )}
      {selected ? <Icon name="clear" /> : null}
    </button>
  );
}

function move(e: KeyboardEvent<HTMLElement>) {
  const tabs = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
  const i = tabs.indexOf(e.target as HTMLButtonElement);
  const back = (i + tabs.length - 1) % tabs.length;
  const ahead = (i + 1) % tabs.length;
  const next = { Home: 0, End: tabs.length - 1, ArrowUp: back, ArrowDown: ahead, ArrowLeft: back, ArrowRight: ahead }[e.key];
  if (next === undefined) return;
  e.preventDefault();
  tabs[next]?.focus();
}

interface SheetProps {
  sheet: RefObject<HTMLDialogElement | null>;
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
}

function Sheet({ sheet, open, onClose, title, children }: SheetProps) {
  const leaving = useLeaving(open, sheet);
  return (
    <dialog className="phone-sheet" ref={sheet} aria-label={title} onClick={e => {
      if (e.target === e.currentTarget && e.clientY < e.currentTarget.getBoundingClientRect().top) onClose();
    }} onClose={e => {
      if (!e.currentTarget.open) onClose();
    }} onCancel={e => {
      e.preventDefault();
      onClose();
    }} {...(leaving ? LEAVING : null)}>
      <div className="phone-grip">
        <h2>{title}</h2>
        <button type="button" onClick={onClose}>Done</button>
      </div>
      {children}
    </dialog>
  );
}

function PhoneSearch() {
  const sheet = useRef<HTMLDialogElement>(null);
  const ctl = useFilterController();
  const { filter } = useFilterState();
  const on = [filter.projects.size, filter.statuses.size, filter.kinds.size, filter.q.trim()].filter(Boolean).length;
  const hidden = useHiddenCards().length;
  const [shown, setShown] = useState(false);
  const close = () => setShown(false);
  const open = () => {
    flushSync(() => setShown(true));
    sheet.current?.querySelector<HTMLInputElement>(".fb-q")?.focus();
  };
  useLayoutEffect(() => {
    const slash = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "/" || !singleKey(e)) return;
      e.preventDefault();
      open();
    };
    document.addEventListener("keydown", slash);
    return () => document.removeEventListener("keydown", slash);
  }, []);
  return (
    <>
      <button className="phone-search" type="button" data-filtered={on ? "" : undefined}
        aria-label={`Search and filters${on ? ", " + on + " on" : ""}${hidden ? `, ${hidden} ${hidden === 1 ? "decision" : "decisions"} hidden` : ""}`} aria-haspopup="dialog" aria-keyshortcuts="/" onClick={open}>
        {hidden ? <b className="num">{hidden}</b> : <Icon name="search" />}
        {hidden ? "hidden" : on ? `Filter · ${on}` : "Search"}
      </button>
      <Sheet sheet={sheet} open={shown} onClose={close} title="Search and filters">
        <div onKeyDown={e => {
          if (!(e.target instanceof HTMLInputElement) || !e.target.matches(".fb-q") || e.nativeEvent.isComposing) return;
          if (e.key === "Escape" && ctl?.clearSearch()) e.preventDefault();
          if (e.key === "Enter") {
            e.preventDefault();
            ctl?.flush();
            close();
          }
        }} onClick={e => {
          if (e.target instanceof Element && e.target.closest(".fb-new")) close();
        }}>
          <FilterBar includeRollups />
        </div>
      </Sheet>
    </>
  );
}

export function PhoneBar({ view, onPick, storage, children, unread }: PhoneViews & { storage: PrefStorage | null; children: ReactNode; unread: boolean }) {
  const { active, select } = usePhoneSection(storage);
  const bar = useRef<HTMLElement>(null);
  const sheet = useRef<HTMLDialogElement>(null);
  const [picking, setPicking] = useState(false);
  const section = sections.find(s => s.id === active) ?? glance;
  const title = section.short ?? section.title;
  const dispatch = view === "dispatch";
  const due = useDueCount();
  const showDue = due > 0 && (!dispatch || section.id === "needs");
  const waiting = usePaneNews("needs");
  const unsent = useBoard((s) => s.notices.filter((n) => n.tone === "fail").length);
  const news = waiting ?? (unsent ? { label: `${unsent} ${unsent === 1 ? "reply" : "replies"} not sent`, urgent: true } : null);
  const index = dispatch ? sections.indexOf(section) : -1;
  const last = useRef(index);
  usePhoneSheets(bar);
  useLayoutEffect(() => {
    const prev = last.current;
    last.current = index;
    if (prev < 0 || index < 0 || prev === index || still()) return;
    const main = bar.current?.closest(".app")?.querySelector("main");
    const x = index > prev ? 32 : -32;
    const slide = main?.animate?.([{ transform: `translateX(${x}px)`, opacity: .65 }, { transform: "none", opacity: 1 }], timing("move"));
    return () => slide?.cancel();
  }, [index]);

  const choose = (id: string) => {
    if (onPick("dispatch")) select(id);
    setPicking(false);
  };
  const show = () => {
    flushSync(() => setPicking(true));
    sheet.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  };
  return (
    <nav className="phone-bar" ref={bar} aria-label="Inspan" data-unread={unread ? "" : undefined}>
      <Sheet title="Dispatch" sheet={sheet} open={picking} onClose={() => setPicking(false)}>
        <div role="tablist" aria-label="Board sections" aria-orientation="vertical" onKeyDown={move}>
          <PhoneTabsContext.Provider value={true}>
            {sections.map(spec => <PhoneTab key={spec.id} spec={spec} selected={spec.id === active} onSelect={() => choose(spec.id)} />)}
          </PhoneTabsContext.Provider>
        </div>
      </Sheet>
      <Readings />
      <ViewTabs view={view} onPick={onPick} dispatch={
        <button type="button" role="tab" className="vtab" id="vtab-dispatch" data-view="dispatch" aria-selected={dispatch}
          tabIndex={dispatch ? 0 : -1} aria-controls="view-dispatch" aria-haspopup={dispatch ? "dialog" : undefined}
          aria-keyshortcuts="1" aria-label={`Dispatch, ${title}${dispatch ? ", choose section" : ""}${news ? ", " + news.label : ""}`}
          aria-description={due ? `${due} waiting on you in Dispatch` : undefined}
          onClick={e => {
            if (!dispatch) {
              if (!onPick("dispatch")) e.currentTarget.parentElement?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
            } else show();
          }}
          onKeyDown={e => {
            if (e.key === "ArrowUp") {
              e.preventDefault();
              show();
            }
          }}
        >
          <span className="phone-symbol">
            {showDue ? <span className="vtab-n num" data-hot="" aria-hidden="true">{due > 999 ? "999+" : due}</span> : <Icon name={section.icon} />}
            {dispatch ? <Icon name="collapse" small /> : null}
          </span>
          <span className="vtab-t">{dispatch ? title : "Dispatch"}</span>
          {news ? <span className="phone-tab-news" data-urgent={news.urgent ? "" : undefined} aria-hidden="true" /> : null}
        </button>
      } />
      <PhoneSearch />
      {children}
    </nav>
  );
}
