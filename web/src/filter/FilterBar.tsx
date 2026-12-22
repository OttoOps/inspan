import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { flushSync } from "react-dom";
import type { BoardContext } from "../api/generated/BoardContext";
import { onForge } from "../forge";
import { Icon } from "../layout/icons";
import { LEAVING, useLeaving } from "../layout/leaving";
import { useRevealPane } from "../layout/nav";
import { feedOf, settledItems } from "../panes/activity";
import { isFail } from "../panes/needs";
import { loosePrs, prRows } from "../panes/prs";
import { flowRowsOf } from "../panes/queue";
import { useDispatch, type DispatchView } from "../panes/useDispatch";
import { modalOpen, singleKey } from "../shell/keys";
import { useBoard } from "../store/react";
import { describeSpec } from "./contexts";
import { editedOf, type FilterController } from "./controller";
import { useBoardFilter, useFilterController, useFilterState, useHiddenCards } from "./FilterProvider";
import { matchingInitiatives } from "./initiatives";
import { gitlabRepos, lookupOf, reposOf, type Lookup } from "./lookup";
import { CARD_KINDS, filtering, knownPlaces, type Filter, PHASES, placeHit, projectValues, withQueuedRepos, type FacetKey, type Known, type ProjectValue } from "./match";
import "./filter.css";

const FACETS: readonly { key: FacetKey; name: string }[] = [
  { key: "projects", name: "Project" },
  { key: "statuses", name: "Status" },
  { key: "kinds", name: "Card kind" },
];

type Popover = FacetKey | "ctx" | null;

function activeNames(f: Filter): string[] {
  return [...FACETS.filter((x) => f[x.key].size > 0).map((x) => x.name), ...(f.q.trim() ? ["Search"] : [])];
}

const andList = (xs: readonly string[]) => (xs.length < 2 ? xs.join("") : `${xs.slice(0, -1).join(", ")} and ${xs[xs.length - 1]}`);

function valuesOf(key: FacetKey, known: Known, picked: ReadonlySet<string>): ProjectValue[] {
  if (key === "projects") return projectValues(known, picked);
  const pairs = key === "statuses" ? PHASES : CARD_KINDS.map((k) => [k, k] as const);
  return pairs.map(([value, label]) => ({ value, label, title: null, place: null }));
}

const isPicked = (set: ReadonlySet<string>, v: ProjectValue) => set.has(v.value) || (!!v.place && [...set].some((x) => placeHit(v.place, x)));

function closeOnEscape(close: () => void) {
  return (e: ReactKeyboardEvent<HTMLElement>) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };
}

interface FacetProps {
  ctl: FilterController;
  fkey: FacetKey;
  name: string;
  known: Known;
  open: boolean;
  setOpen: (p: Popover, focusButton?: boolean) => void;
}

function Facet({ ctl, fkey, name, known, open, setOpen }: FacetProps) {
  const set = useFilterState().filter[fkey];
  const [find, setFind] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const leaving = useLeaving(open, pop);
  const popId = useId();
  const values = useMemo(() => valuesOf(fkey, known, set), [fkey, known, set]);
  const q = find.trim().toLowerCase();
  const listed = q ? values.filter((v) => v.label.toLowerCase().includes(q) || (v.title ?? "").toLowerCase().includes(q)) : values;
  const one = set.size === 1 ? (values.find((v) => isPicked(set, v))?.label ?? [...set][0]) : null;
  const what = name.toLowerCase();

  useEffect(() => {
    if (!open) return;
    setFind("");
    input.current?.focus();
  }, [open]);

  const pickFirst = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
    e.preventDefault();
    const first = listed[0];
    if (first) ctl.toggle(fkey, first.value, !isPicked(set, first), first.place);
  };

  return (
    <span className="fb-facet" data-facet={fkey}>
      <button
        type="button"
        className="fb-btn"
        data-on={set.size ? "" : undefined}
        aria-haspopup="true"
        aria-expanded={open}
        aria-controls={popId}
        aria-label={`${name} filter${set.size ? `, ${set.size} selected` : ""}`}
        onClick={() => setOpen(open ? null : fkey, open)}
      >
        <span className="fb-lbl">
          {name}
          {set.size ? `: ${one ?? set.size}` : ""}
        </span>
        <Icon name="chevron" small />
      </button>
      <div ref={pop} className="fb-pop" id={popId} role="group" aria-label={`${name} filter`} hidden={!open && !leaving} onKeyDown={closeOnEscape(() => setOpen(null, true))} {...(leaving ? LEAVING : null)}>
        <input
          ref={input}
          type="text"
          className="fb-find"
          data-reload-safe=""
          autoComplete="off"
          placeholder={`Find a ${what}`}
          aria-label={`Find a ${what}`}
          value={find}
          onChange={(e) => setFind(e.target.value)}
          onKeyDown={pickFirst}
        />
        <div className="fb-opts">
          {listed.map((v) => (
            <label key={v.value} className="fb-opt" title={v.title ?? undefined}>
              <input type="checkbox" checked={isPicked(set, v)} onChange={(e) => ctl.toggle(fkey, v.value, e.target.checked, v.place)} />
              <span>{v.label}</span>
            </label>
          ))}
        </div>
        <div className="fb-row">
          {listed.length ? <span /> : <span className="fb-meta">No match</span>}
          {set.size ? (
            <button type="button" className="fb-btn fb-quiet" onClick={() => ctl.clearFacet(fkey)}>
              Clear
            </button>
          ) : null}
        </div>
      </div>
    </span>
  );
}

type Form = "new" | "rename" | null;

interface ContextMenuProps {
  ctl: FilterController;
  known: Known;
  open: boolean;
  setOpen: (p: Popover, focusButton?: boolean) => void;
}

function ContextMenu({ ctl, known, open, setOpen }: ContextMenuProps) {
  const s = useFilterState();
  const c = s.active;
  const on = filtering(s.filter);
  const edited = editedOf(s);
  const [form, setForm] = useState<Form>(null);
  const [name, setName] = useState("");
  const [armed, setArmed] = useState(false);
  const [err, setErr] = useState("");
  const pop = useRef<HTMLDivElement>(null);
  const leaving = useLeaving(open, pop);
  const field = useRef<HTMLInputElement>(null);
  const forms = useRef(0);
  const popId = useId();
  const nameId = useId();

  const focusPicked = () => pop.current?.querySelector<HTMLElement>('.fb-ctxopt[aria-pressed="true"], .fb-ctxopt')?.focus();

  useEffect(() => {
    if (!open) return;
    setForm(null);
    setArmed(false);
    setErr("");
    focusPicked();
  }, [open]);

  useEffect(() => {
    if (form) field.current?.focus();
  }, [form]);

  const fail = (msg: string) => {
    setErr(msg);
    ctl.announce(msg);
  };

  const openForm = (mode: Exclude<Form, null>) => {
    forms.current += 1;
    setForm(mode);
    setArmed(false);
    setErr("");
    setName(mode === "rename" && c ? c.name : "");
  };

  const closeForm = () => {
    setForm(null);
    setErr("");
    requestAnimationFrame(focusPicked);
  };

  const submit = async () => {
    if (!form || s.busy) return;
    const mine = forms.current;
    const mode = form;
    const out = mode === "rename" ? await ctl.rename(name) : await ctl.saveNew(name);
    const same = forms.current === mine;
    if (out === null) {
      if (same) setOpen(null, true);
    } else if (same) fail(out);
    else ctl.announce(out);
  };

  const saveTo = async () => {
    const out = await ctl.saveTo();
    if (out === null) setOpen(null, true);
    else fail(out);
  };

  const remove = async () => {
    if (!armed) {
      setArmed(true);
      return;
    }
    const out = await ctl.remove();
    if (out === null) setOpen(null, true);
    else {
      setArmed(false);
      fail(out);
    }
  };

  const pick = (id: string) => {
    ctl.pick(id);
    setOpen(null, true);
  };

  const escape = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    if (form) closeForm();
    else setOpen(null, true);
  };

  const items: { id: string; name: string; ctx: BoardContext | null }[] = [{ id: "", name: "All", ctx: null }, ...s.contexts.map((x) => ({ id: x.id, name: x.name, ctx: x }))];
  const label = c ? c.name : on ? "Unsaved filter" : "All";

  return (
    <span className="fb-facet fb-ctx">
      <button
        type="button"
        className="fb-btn"
        data-on={c ? "" : undefined}
        aria-haspopup="true"
        aria-expanded={open}
        aria-controls={popId}
        title={c ? describeSpec(c.spec, known) : undefined}
        onClick={() => setOpen(open ? null : "ctx", open)}
      >
        <span className="fb-lbl">Context: {label}</span>
        {c && edited ? <span className="fb-edited">{" (edited)"}</span> : null}
        <Icon name="chevron" small />
      </button>
      <div ref={pop} className="fb-pop" id={popId} role="group" aria-label="Contexts" hidden={!open && !leaving} onKeyDown={escape} {...(leaving ? LEAVING : null)}>
        <div className="fb-ctxopts">
          {items.map((it) => (
            <button
              key={it.id || "all"}
              type="button"
              className="fb-btn fb-ctxopt"
              aria-pressed={c ? it.id === c.id : !it.id && !on}
              title={it.ctx ? describeSpec(it.ctx.spec, known) : "Clear every filter"}
              onClick={() => pick(it.id)}
            >
              <span>{it.name}</span>
            </button>
          ))}
        </div>
        {form ? (
          <div className="fb-ctxform">
            <label className="fb-meta" htmlFor={nameId}>
              {form === "rename" && c ? `New name for ${c.name}` : "Name for this filter"}
            </label>
            <input
              ref={field}
              id={nameId}
              type="text"
              className="fb-find"
              autoComplete="off"
              value={name}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
                e.preventDefault();
                void submit();
              }}
            />
            <div className="fb-row">
              <button type="button" className="fb-btn fb-go" aria-disabled={s.busy || undefined} onClick={() => void submit()}>
                Save
              </button>
              <button type="button" className="fb-btn fb-quiet" onClick={closeForm}>
                Cancel
              </button>
            </div>
          </div>
        ) : (
          <div className="fb-ctxacts">
            {on ? (
              <button type="button" className="fb-btn fb-quiet" onClick={() => openForm("new")}>
                Save filter as a new context
              </button>
            ) : null}
            {c && edited ? (
              <button type="button" className="fb-btn fb-quiet" aria-disabled={s.busy || undefined} onClick={() => void saveTo()}>
                <span className="fb-lbl">Save filter to {c.name}</span>
              </button>
            ) : null}
            {c ? (
              <button type="button" className="fb-btn fb-quiet" onClick={() => openForm("rename")}>
                <span className="fb-lbl">Rename {c.name}</span>
              </button>
            ) : null}
            {c ? (
              <button
                type="button"
                className="fb-btn fb-quiet"
                data-armed={armed ? "" : undefined}
                aria-disabled={s.busy || undefined}
                onClick={() => void remove()}
              >
                <span className="fb-lbl">{armed ? `Click again to delete ${c.name}` : `Delete ${c.name}`}</span>
              </button>
            ) : null}
          </div>
        )}
        {err ? (
          <p className="fb-meta fb-err" role="alert">
            {err}
          </p>
        ) : null}
      </div>
    </span>
  );
}

export interface BoardMiss {
  q: string;
  lookup: Lookup | null;
}

function useBoardMiss(view: DispatchView | null, includeRollups: boolean): BoardMiss | null {
  const { filter } = useFilterState();
  const f = useBoardFilter();
  const flow = useBoard((s) => s.flow.data);
  return useMemo(() => {
    const q = filter.q.trim();
    if (!f.on || !view) return null;
    const { board, d } = view;
    if (board.cards.some(f.card) || d.open.some(f.ticket) || matchingInitiatives(d, view.fx, f, includeRollups).size || prRows(d.tickets, board.cards, loosePrs(board.loosePrs)).some(f.pr)) return null;
    if (board.newIssues.some(f.newIssue) || board.dismissedIssues.some(f.newIssue)) return null;
    if (flowRowsOf(board.flow ? flow : null).some((r) => f.flowIssue(r.i, r.phase))) return null;
    if (feedOf(board).some(f.feed) || settledItems(board, "").some(f.settled)) return null;
    return { q, lookup: q ? lookupOf(q, reposOf(knownPlaces(board), gitlabRepos([...board.tree, ...board.settled.tickets]))) : null };
  }, [filter.q, f, view, flow, includeRollups]);
}

function SearchIcon() {
  return (
    <svg className="fb-search-ico" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5 14 14" />
    </svg>
  );
}

export function FilterBar({ includeRollups = false, glance = false }: { includeRollups?: boolean; glance?: boolean }) {
  const ctl = useFilterController();
  const s = useFilterState();
  const board = useBoard((x) => x.board);
  const view = useDispatch(0);
  const known = useMemo(() => withQueuedRepos(knownPlaces(board), view?.d.ticketless ?? []), [board, view]);
  const hidden = useHiddenCards();
  const miss = useBoardMiss(view, includeRollups);
  const reveal = useRevealPane();
  const [open, setOpenState] = useState<Popover>(null);
  const [expanded, setExpanded] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const searchId = useId();
  const toggler = useRef<HTMLButtonElement>(null);
  const on = filtering(s.filter);
  const names = activeNames(s.filter);

  const setOpen = (next: Popover, focusButton = false) => {
    const was = open;
    setOpenState(next);
    if (!focusButton || !was) return;
    const sel = was === "ctx" ? ".fb-ctx > .fb-btn" : `[data-facet="${was}"] > .fb-btn`;
    requestAnimationFrame(() => root.current?.querySelector<HTMLElement>(sel)?.focus());
  };

  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpenState(null);
    };
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open]);

  useEffect(() => {
    const slash = (e: KeyboardEvent) => {
      if (e.key !== "/" || !singleKey(e)) return;
      e.preventDefault();
      flushSync(() => setExpanded(true));
      search.current?.focus();
    };
    window.addEventListener("keydown", slash);
    return () => window.removeEventListener("keydown", slash);
  }, []);

  if (!ctl) return null;

  const showAll = () => {
    ctl.pick("", true);
    ctl.announce("Filter cleared. Showing every decision.");
    reveal("needs");
  };

  const clearAll = () => {
    ctl.pick("", true);
    ctl.announce("Every filter cleared.");
    if (shown || !toggler.current?.getClientRects().length) search.current?.focus();
    else toggler.current.focus();
  };

  const escapeSearch = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key !== "Escape" || modalOpen() || !(s.draft || s.filter.q)) return;
    e.preventDefault();
    e.stopPropagation();
    ctl.clearSearch();
  };

  const urgent = hidden.some(isFail);
  const n = hidden.length;
  const typed = !!(s.draft || s.filter.q);
  const shown = expanded || open !== null;
  const quiet = !glance && !on && open === null;

  const toggle = () => {
    if (shown) {
      setExpanded(false);
      setOpenState(null);
      return;
    }
    flushSync(() => setExpanded(true));
    search.current?.focus();
  };

  return (
    <div ref={root} className="fbar" role="search" aria-label="Filter the board" data-glance={glance ? "" : undefined} data-open={shown ? "" : undefined} data-typed={typed ? "" : undefined}>
      <div className="fb-ctls">
        <button
          ref={toggler}
          type="button"
          className="fb-btn fb-toggle"
          aria-expanded={shown}
          aria-controls={searchId}
          aria-label={on ? `Search and filters, ${names.length} on` : "Search and filters"}
          onClick={toggle}
        >
          <SearchIcon />
          {on ? <span className="fb-n num">{names.length}</span> : null}
        </button>
        {quiet ? <span className="fb-cue" aria-hidden="true"><Icon name="filter" /></span> : null}
        <span className="fb-pick" data-quiet={quiet ? "" : undefined}>
        <ContextMenu ctl={ctl} known={known} open={open === "ctx"} setOpen={setOpen} />
        <span className="fb-facets">
          {FACETS.map((f) => (
            <Facet key={f.key} ctl={ctl} fkey={f.key} name={f.name} known={known} open={open === f.key} setOpen={setOpen} />
          ))}
        </span>
        </span>
        {on ? (
          <button
            type="button"
            className="fb-btn fb-quiet fb-clear"
            aria-label={`Clear filters: ${andList(names)} on`}
            title={`${andList(names)} on`}
            onClick={clearAll}
          >
            Clear filters <span className="fb-n num">{names.length}</span>
          </button>
        ) : null}
        {n ? (
          <button
            type="button"
            className="fb-new"
            data-urgent={urgent ? "" : undefined}
            aria-label={`${n} ${n > 1 ? "new decisions" : "new decision"} hidden by the filter. Clear the filter to show them`}
            onClick={showAll}
          >
            {n} hidden
          </button>
        ) : null}
        <span className="fb-search">
          <SearchIcon />
          <input
            ref={search}
            id={searchId}
            type="search"
            className="fb-q"
            data-reload-safe=""
            placeholder={glance ? "Search tickets, cards and activity (/)" : "Search board (/)"}
            title="Search tickets, cards and activity"
            aria-label="Search the board"
            aria-keyshortcuts="/"
            autoComplete="off"
            value={s.draft}
            onChange={(e) => ctl.type(e.target.value)}
            onKeyDown={escapeSearch}
          />
        </span>
      </div>
      {miss ? (
        <p className="fb-miss" role="status">
          <span>Nothing on the board matches {miss.lookup ? miss.lookup.label : miss.q ? `“${miss.q}”` : "the filter"}.</span>
          {miss.lookup?.url ? (
            <a href={miss.lookup.url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${miss.lookup.label} ${onForge(miss.lookup.url)}`}>
              {`Open ${onForge(miss.lookup.url)}`}
            </a>
          ) : null}
          {miss.lookup?.choices?.map((c) => (
            <a key={c.url} href={c.url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${c.label} ${onForge(c.url)}`}>
              {`Open ${c.label}`}
            </a>
          ))}
        </p>
      ) : null}
      <p className="sr" role="status" aria-live="polite">
        {s.note?.text ?? ""}
      </p>
    </div>
  );
}
