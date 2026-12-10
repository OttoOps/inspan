import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemePicked } from "../api/generated/ThemePicked";
import type { ThemeChoice, ThemeClient } from "../api/themes";
import { Icon } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { useOutside } from "../shell/popover";
import type { ActiveTheme } from "../api/generated/ActiveTheme";
import { holdKeys } from "../shell/keys";
import { createPainter, paintedRev, swapSheet, type ThemePainter } from "./paint";
import { choiceFor, currentKey, currentModes, DEFAULT_KEY, filterEntries, moveHighlight, pickWord, targetMode, themeEntries, undoChoice, type PickTarget, type ThemeEntry } from "./picker";
import { resolveDark, serverTheme, type Prefs, type PrefsPatch } from "./prefs";
import type { ResolvedPalette } from "./roles";
import { MODE_OPTIONS, Segmented, type SegmentOption } from "./Segmented";
import "../panes/needs.css";
import "../shell/toast.css";
import "./picker.css";

export const TOAST_MS = 8000;
const DARK_QUERY = "(prefers-color-scheme: dark)";

const TARGET_OPTIONS: readonly SegmentOption<PickTarget>[] = [
  { value: "both", label: "Both modes" },
  { value: "light", label: "Light", icon: "themeLight" },
  { value: "dark", label: "Dark", icon: "themeDark" },
];

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

function systemDark(): boolean {
  return typeof window.matchMedia === "function" ? window.matchMedia(DARK_QUERY).matches : true;
}

function coarsePointer(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(pointer: coarse)").matches;
}

function useSystemDark(): boolean {
  const [dark, setDark] = useState(systemDark);
  useEffect(() => {
    if (typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(DARK_QUERY);
    const follow = () => setDark(query.matches);
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, []);
  return dark;
}

function wireStyle(p: ResolvedPalette): CSSProperties {
  return {
    "--tw-canvas": p.canvas,
    "--tw-header": p.header,
    "--tw-surface": p.surface,
    "--tw-border": p.border,
    "--tw-text": p.text,
    "--tw-text-2": p["text-3"],
    "--tw-interrupt": p["interrupt-fill"],
    "--tw-active": p["active-fill"],
    "--tw-done": p["done-fill"],
    "--tw-blocker": p["blocker-fill"],
    "--tw-go": p.go,
  } as CSSProperties;
}

function Wireframe({ palette }: { palette: ResolvedPalette }) {
  return (
    <span className="tp-wire" style={wireStyle(palette)} aria-hidden="true">
      <span className="tp-wire-head">
        <span className="tp-wire-go" />
      </span>
      <span className="tp-wire-body">
        <span className="tp-wire-card">
          <span className="tp-wire-line" />
          <span className="tp-wire-line is-short" />
        </span>
        <span className="tp-wire-marks">
          <span className="tp-wire-dot is-interrupt" />
          <span className="tp-wire-dot is-active" />
          <span className="tp-wire-dot is-done" />
          <span className="tp-wire-dot is-blocker" />
        </span>
      </span>
    </span>
  );
}

interface Toast {
  seq: number;
  text: string;
  undo: ThemeChoice | null;
  fail: boolean;
}

function useToast(): [Toast | null, (t: Omit<Toast, "seq"> | null) => void, (held: boolean) => void] {
  const [toast, setToast] = useState<Toast | null>(null);
  const seq = useRef(0);
  const timer = useRef(0);
  const held = useRef(false);
  const arm = useCallback(() => {
    window.clearTimeout(timer.current);
    if (!held.current) timer.current = window.setTimeout(() => setToast(null), TOAST_MS);
  }, []);
  const show = useCallback(
    (t: Omit<Toast, "seq"> | null) => {
      window.clearTimeout(timer.current);
      if (!t) {
        held.current = false;
        return setToast(null);
      }
      seq.current += 1;
      setToast({ ...t, seq: seq.current });
      arm();
    },
    [arm],
  );
  const hold = useCallback(
    (h: boolean) => {
      held.current = h;
      if (h) window.clearTimeout(timer.current);
      else arm();
    },
    [arm],
  );
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return [toast, show, hold];
}

export interface ThemePickerProps {
  themes: ThemeClient;
  prefs: Prefs;
  setPrefs: (patch: PrefsPatch) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  painter?: ThemePainter;
}

type Settled = { saved: ThemePicked; paintError: string | null };

const NAV_KEYS = new Set(["ArrowDown", "ArrowUp", "Home", "End", "Enter"]);

export function ThemePicker({ themes, prefs, setPrefs, open, onOpenChange, painter: given }: ThemePickerProps) {
  const [painter] = useState(() => given ?? createPainter());
  const dark = resolveDark(prefs.theme, useSystemDark());
  const [active, setActive] = useState<ActiveTheme>(() => serverTheme());
  const [target, setTarget] = useState<PickTarget>("both");
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setTarget("both");
  }
  const [library, setLibrary] = useState<readonly StoredTheme[] | null>(null);
  const [loadError, setLoadError] = useState("");
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [toast, showToast, holdToast] = useToast();
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const toastEl = useRef<HTMLSpanElement>(null);
  const listId = useId();
  const popId = useId();
  const loads = useRef(0);
  const writes = useRef(0);
  const inflight = useRef(0);
  const scrollNext = useRef(false);

  const entries = useMemo(() => themeEntries(prefs.skin, library ?? []), [prefs.skin, library]);
  const shown = useMemo(() => filterEntries(entries, query), [entries, query]);
  const pickDark = targetMode(target, dark) === "dark";
  const current = currentKey(active, pickDark);
  const lit = shown.find((e) => e.key === highlight) ?? (query.trim() ? shown[0] : shown.find((e) => e.key === current)) ?? null;
  const optId = (key: string) => `${listId}-${key.replace(/[^a-zA-Z0-9_-]/g, "_")}`;

  const load = useCallback(() => {
    const n = ++loads.current;
    const asOf = writes.current;
    const during = inflight.current > 0;
    setLoadError("");
    themes.list().then(
      (got) => {
        if (n !== loads.current) return;
        setLibrary(got.themes);
        if (during || inflight.current > 0 || asOf !== writes.current) return;
        if (got.rev === paintedRev(document)) return setActive(got.active);
        swapSheet(document, got.rev, got.active).then(
          (installed) => {
            if (installed && asOf === writes.current && inflight.current === 0) setActive(got.active);
          },
          () => undefined,
        );
      },
      (e: unknown) => {
        if (n === loads.current) setLoadError(errorText(e));
      },
    );
  }, [themes]);

  const close = useCallback(
    (focus: boolean) => {
      scrollNext.current = false;
      onOpenChange(false);
      if (focus) btn.current?.focus();
    },
    [onOpenChange],
  );

  useEffect(() => {
    if (!open) return;
    scrollNext.current = false;
    setQuery("");
    setHighlight(null);
    load();
    const away = () => close(false);
    window.addEventListener("blur", away);
    const release = holdKeys(() => true);
    return () => {
      window.removeEventListener("blur", away);
      release();
    };
  }, [open, load, close]);

  useLayoutEffect(() => {
    if (!open) return;
    if (coarsePointer()) list.current?.focus();
    else search.current?.focus();
  }, [open]);

  useEffect(() => {
    if (open && lit && (lit.key !== current || pickDark !== dark)) painter.preview(lit.theme, pickDark);
    else painter.restore();
  }, [open, lit, current, pickDark, dark, painter]);

  useEffect(() => () => painter.restore(), [painter]);

  const litKey = lit?.key ?? null;
  useEffect(() => {
    if (!open || !litKey || !scrollNext.current) return;
    scrollNext.current = false;
    document.getElementById(optId(litKey))?.scrollIntoView?.({ block: "nearest" });
  });

  useLayoutEffect(() => {
    const el = toastEl.current;
    const root = document.documentElement;
    if (!toast || !el) return;
    const room = () => root.style.setProperty("--tp-toast-room", `${Math.ceil(el.getBoundingClientRect().height) + 8}px`);
    room();
    const watch = new ResizeObserver(room);
    watch.observe(el);
    return () => {
      watch.disconnect();
      root.style.removeProperty("--tp-toast-room");
    };
  }, [toast]);

  useOutside(open, wrap, () => close(false));

  const settle = useCallback(
    async (choice: ThemeChoice): Promise<Settled> => {
      writes.current += 1;
      inflight.current += 1;
      try {
        const saved = await themes.pick(choice);
        setActive(saved.active);
        try {
          await painter.commit(saved.rev, saved.active);
          return { saved, paintError: null };
        } catch (e) {
          return { saved, paintError: errorText(e) };
        }
      } finally {
        inflight.current -= 1;
      }
    },
    [themes, painter],
  );

  const apply = useCallback(
    async (entry: ThemeEntry) => {
      if (busy) return;
      setBusy(true);
      painter.hold(pickDark === dark && entry.key !== current ? entry.theme : null, dark);
      close(true);
      const word = pickWord(target);
      try {
        const { saved, paintError } = await settle(choiceFor(entry, target));
        const undo = undoChoice(saved.previous);
        if (paintError) showToast({ text: `${word} ${entry.name} is saved, but ${paintError}. Reload the page to see it.`, undo, fail: true });
        else showToast({ text: `${word}: ${entry.name}.`, undo, fail: false });
      } catch (e) {
        painter.release();
        showToast({ text: `Could not switch the theme: ${errorText(e)}`, undo: null, fail: true });
      } finally {
        setBusy(false);
      }
    },
    [busy, target, pickDark, dark, current, painter, close, settle, showToast],
  );

  const refocus = useCallback(() => {
    if (document.activeElement?.closest(".tp-toast")) btn.current?.focus();
  }, []);

  const undo = useCallback(
    async (choice: ThemeChoice) => {
      if (busy) return;
      refocus();
      setBusy(true);
      painter.hold(null, dark);
      try {
        const { paintError } = await settle(choice);
        if (paintError) showToast({ text: `The previous theme is saved, but ${paintError}. Reload the page to see it.`, undo: null, fail: true });
        else showToast({ text: "Restored the previous theme.", undo: null, fail: false });
      } catch (e) {
        painter.release();
        showToast({ text: `Could not restore the previous theme: ${errorText(e)}`, undo: choice, fail: true });
      } finally {
        setBusy(false);
      }
    },
    [busy, dark, painter, settle, showToast, refocus],
  );

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
      return;
    }
    const inSearch = e.target === search.current;
    if (!NAV_KEYS.has(e.key) || !(inSearch || e.target === list.current || e.target === pop.current)) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      scrollNext.current = true;
      setHighlight(moveHighlight(shown.map((x) => x.key), lit?.key ?? null, e.key === "ArrowDown" ? 1 : -1));
      return;
    }
    if (e.key === "Home" || e.key === "End") {
      if (inSearch) return;
      e.preventDefault();
      scrollNext.current = true;
      setHighlight((e.key === "Home" ? shown[0] : shown[shown.length - 1])?.key ?? null);
      return;
    }
    e.preventDefault();
    const target = lit ?? shown[0];
    if (target) void apply(target);
  };

  const option = (entry: ThemeEntry) => {
    const modes = currentModes(active, entry.key);
    return (
      <div
        key={entry.key}
        id={optId(entry.key)}
        role="option"
        className="tp-opt"
        aria-selected={entry.key === lit?.key}
        data-current={entry.key === current ? "" : undefined}
        data-theme-key={entry.key}
        onPointerEnter={() => setHighlight(entry.key)}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => void apply(entry)}
      >
        <Wireframe palette={entry.theme[pickDark ? "dark" : "light"]} />
        <span className="tp-name">
          {entry.name}
          {entry.detail ? <span className="tp-detail">{entry.detail}</span> : null}
        </span>
        {modes.length === 2 ? (
          <span className="tp-current">
            <Icon name="clear" small />
            <span className="sr">, current</span>
          </span>
        ) : modes.length === 1 ? (
          <span className="tp-current" title={`Current for ${modes[0]} mode`}>
            <Icon name="clear" small />
            <Icon name={modes[0] === "light" ? "themeLight" : "themeDark"} small />
            <span className="sr">{`, current for ${modes[0]} mode`}</span>
          </span>
        ) : null}
      </div>
    );
  };

  const group = (name: string, items: ThemeEntry[], extra?: ReactNode) => {
    const head = `${listId}-${name.replace(/\W/g, "")}`;
    if (!items.length && !extra) return null;
    return (
      <div role="group" aria-labelledby={head} className="tp-group">
        <div role="presentation" id={head} className="tp-group-head">
          {name}
        </div>
        {items.map(option)}
        {extra}
      </div>
    );
  };

  const builtins = shown.filter((e) => e.group === "builtin");
  const mine = shown.filter((e) => e.group === "library");
  const libraryNote =
    library === null && !loadError ? (
      <div role="presentation" className="tp-note">
        Loading your themes…
      </div>
    ) : loadError ? (
      <div role="presentation" className="tp-note is-fail">
        Could not load your themes: {loadError}{" "}
        <button
          type="button"
          className="pbtn quiet"
          onClick={() => {
            if (coarsePointer()) list.current?.focus();
            else search.current?.focus();
            load();
          }}
        >
          Retry
        </button>
      </div>
    ) : null;
  const activeDescendant = lit ? optId(lit.key) : undefined;

  return (
    <span className="tp" ref={wrap}>
      <IconButton
        ref={btn}
        icon="palette"
        label="Themes"
        keys="Shift+T"
        className="hbtn ib tp-btn"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? popId : undefined}
        aria-keyshortcuts="Shift+T"
        onMouseDown={(e) => {
          if (open) e.preventDefault();
        }}
        onClick={() => (open ? close(true) : onOpenChange(true))}
      />
      {open ? (
        <div
          className="pop tp-pop"
          id={popId}
          ref={pop}
          role="dialog"
          aria-label="Themes"
          tabIndex={-1}
          onKeyDown={onKeyDown}
          onBlur={(e) => {
            const to = e.relatedTarget;
            if (to === null || (to instanceof Node && pop.current?.contains(to))) return;
            close(false);
          }}
        >
          <div className="tp-modes">
            <Segmented legend="Mode" options={MODE_OPTIONS} value={prefs.theme} onChange={(theme) => setPrefs({ theme })} />
            <Segmented
              legend="Theme for"
              options={TARGET_OPTIONS}
              value={target}
              onChange={(next) => {
                setTarget(next);
                setHighlight(null);
              }}
            />
          </div>
          <input
            ref={search}
            className="tp-search"
            type="search"
            role="combobox"
            aria-label="Search themes"
            aria-expanded="true"
            aria-controls={listId}
            aria-autocomplete="list"
            aria-activedescendant={activeDescendant}
            placeholder="Search themes"
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div className="tp-list" id={listId} ref={list} role="listbox" aria-label="Themes" tabIndex={-1} aria-activedescendant={activeDescendant}>
            {shown.filter((e) => e.key === DEFAULT_KEY).map(option)}
            {group("Built-in", builtins)}
            {group("Your themes", mine, query.trim() ? null : libraryNote)}
            {shown.length === 0 ? (
              <div role="presentation" className="tp-note">
                No theme matches “{query.trim()}”.
              </div>
            ) : null}
          </div>
        </div>
      ) : null}
      {toast ? (
        <span className="nc-toast-dock tp-toast-dock">
          <span
            ref={toastEl}
            className={`nc-alert nc-toast tp-toast${toast.fail ? " is-fail" : ""}`}
            role={toast.fail ? "alert" : "status"}
            onPointerEnter={() => holdToast(true)}
            onPointerLeave={() => holdToast(false)}
            onFocus={() => holdToast(true)}
            onBlur={(e) => holdToast(e.currentTarget.contains(e.relatedTarget as Node | null))}
          >
            <span className="nc-toast-main">
              <Icon name={toast.fail ? "warning" : "palette"} small />
              <span key={toast.seq} className="nc-alert-text">
                {toast.text}
              </span>
            </span>
            <span className="nc-toast-acts">
              {toast.undo ? (
                <button type="button" className="nc-btn tp-undo" disabled={busy} onClick={() => toast.undo && void undo(toast.undo)}>
                  Undo
                </button>
              ) : null}
              <IconButton
                icon="dismiss"
                small
                label="Dismiss this notice"
                className="nc-btn nc-quiet nc-ic"
                onClick={() => {
                  refocus();
                  showToast(null);
                }}
              />
            </span>
          </span>
        </span>
      ) : null}
    </span>
  );
}
