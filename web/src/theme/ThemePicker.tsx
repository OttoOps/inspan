import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { ThemeClient } from "../api/themes";
import type { Ask } from "../panes/activity";
import { Exits, Layer } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { useOutside } from "../shell/popover";
import { holdKeys } from "../shell/keys";
import { DescribeBox, type DescribeFocus, type DescribeRequest } from "./DescribeBox";
import { editTarget, seedFile, type EditTarget } from "./editor";
import type { Appearance } from "./generate";
import { errorText, ThemeLibrary, type Notice, type Undo } from "./library";
import { createPainter, type ThemePainter } from "./paint";
import {
  currentKey,
  currentModes,
  DEFAULT_KEY,
  draftsOf,
  draftSince,
  filterEntries,
  groupPacks,
  isPack,
  moveHighlight,
  packIndex,
  shortNames,
  shownVariant,
  switchTarget,
  targetMode,
  themeEntries,
  type PackGroup,
  type PickTarget,
  type ThemeEntry,
} from "./picker";
import { resolveDark, type Prefs, type PrefsPatch } from "./prefs";
import type { ThemeFile } from "./schema";
import { MODE_OPTIONS, Segmented, type SegmentOption } from "./Segmented";
import { ThemeEditor } from "./ThemeEditor";
import { Wireframe } from "./Wireframe";
import "../panes/needs.css";
import "../shell/toast.css";
import "./picker.css";
import "./import.css";

export const TOAST_MS = 8000;
export const DRAFT_POLL_MS = 3000;
const DARK_QUERY = "(prefers-color-scheme: dark)";
const NOT_LOADED = "Your themes have not loaded yet. Press Enter again once they show.";

export const TARGET_OPTIONS: readonly SegmentOption<PickTarget>[] = [
  { value: "both", label: "Both modes" },
  { value: "light", label: "Light", icon: "themeLight" },
  { value: "dark", label: "Dark", icon: "themeDark" },
];

function systemDark(): boolean {
  return typeof window.matchMedia === "function" ? window.matchMedia(DARK_QUERY).matches : true;
}

function coarsePointer(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(pointer: coarse)").matches;
}

export function useSystemDark(): boolean {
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

export interface Editing {
  target: EditTarget;
  mode: Appearance;
  pick: PickTarget;
  from: string | null;
}

interface Toast extends Notice {
  seq: number;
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
  asks?: readonly Ask[];
  prefs: Prefs;
  setPrefs: (patch: PrefsPatch) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  focusDescribe?: boolean;
  onImport?: (from: HTMLElement | null, target: PickTarget) => void;
  painter?: ThemePainter;
  library?: ThemeLibrary;
  opener?: RefObject<HTMLElement | null>;
}

const NAV_KEYS = new Set(["ArrowDown", "ArrowUp", "Home", "End", "Enter"]);
const SWITCH_KEYS = new Set(["ArrowLeft", "ArrowRight"]);

export function ThemePicker({ themes, asks, prefs, setPrefs, open, onOpenChange, focusDescribe = false, onImport, painter: given, library: shared, opener }: ThemePickerProps) {
  const [painter] = useState(() => given ?? createPainter());
  const [own] = useState(() => (shared ? null : new ThemeLibrary(themes)));
  const store = shared ?? own!;
  useEffect(() => {
    if (!own) return;
    own.open();
    return () => own.close();
  }, [own]);
  const { themes: library, active, loadError, loaded } = useSyncExternalStore(store.subscribe, store.snapshot);
  const dark = resolveDark(prefs.theme, useSystemDark());
  const [target, setTarget] = useState<PickTarget>("both");
  const [editing, setEditing] = useState<(Editing & { n: number }) | null>(null);
  const edits = useRef(0);
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setTarget("both");
    else setEditing(null);
  }
  const editingNow = useRef<Editing | null>(null);
  editingNow.current = editing;
  const editorBusy = useRef(false);
  const editorTouched = useRef(0);
  const editorWritingNow = useRef(false);
  const [editorWriting, setEditorWriting] = useState(false);
  const editorWrites = useCallback((writing: boolean) => {
    editorWritingNow.current = writing;
    setEditorWriting(writing);
  }, []);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState<string | null>(null);
  const [chosen, setChosen] = useState<Readonly<Record<string, string>>>({});
  const [busy, setBusy] = useState(false);
  const [toast, showToast, holdToast] = useToast();
  const [request, setRequest] = useState<DescribeRequest | null>(null);
  const [sending, setSending] = useState(false);
  const [askError, setAskError] = useState("");
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const back = opener ?? btn;
  const pop = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const describeFocus = useRef<DescribeFocus>(null);
  const listId = useId();
  const popId = useId();
  useEffect(
    () => () => {
      editingNow.current = null;
    },
    [],
  );
  const scrollNext = useRef(false);
  const shownDraft = useRef<string | null>(null);
  const draftNow = useRef<string | null>(null);

  const entries = useMemo(() => themeEntries(prefs.skin, library ?? []), [prefs.skin, library]);
  const pickDark = targetMode(target, dark) === "dark";
  const current = currentKey(active, pickDark);
  const searching = query.trim() !== "";
  const packOfKey = useMemo(() => packIndex(entries), [entries]);
  const listed = useMemo(() => (searching ? filterEntries(entries, query) : groupPacks(entries)), [entries, query, searching]);
  const pickFor = (entry: ThemeEntry): PickTarget => {
    const group = packOfKey.get(entry.key);
    return group ? switchTarget(active, group, target) : target;
  };
  const darkFor = (entry: ThemeEntry) => targetMode(pickFor(entry), dark) === "dark";
  const shown = listed.map((item) => {
    if (!isPack(item)) return item;
    const pick = item.variants.some((v) => v.key === highlight) ? highlight : chosen[item.key];
    return shownVariant(active, item, targetMode(switchTarget(active, item, target), dark), pick);
  });
  const lit = shown.find((e) => e.key === highlight) ?? (searching ? shown[0] : (shown.find((e) => e.key === current) ?? shown.find((e) => packOfKey.get(e.key)?.variants.some((v) => v.key === current)))) ?? null;
  const litDark = lit ? darkFor(lit) : pickDark;
  const litCurrent = currentKey(active, litDark);
  const twins = new Set(shown.filter((e, i) => e.pack && shown.some((o, j) => j !== i && o.name === e.name)).map((e) => e.key));
  const draft = request ? draftSince(entries, request.at) : null;
  const notice = useMemo(() => (request ? [] : draftsOf(entries)), [request, entries]);
  draftNow.current = draft?.key ?? null;
  const asked = request ? (asks?.find((a) => (request.id !== null && a.id === request.id) || (request.launch !== null && a.request === request.launch)) ?? null) : null;
  const askDone = asked !== null && asked.status !== "running" && asked.status !== "waiting";
  const [doneAfter, setDoneAfter] = useState<{ id: string; load: number } | null>(null);
  const answered = askDone && doneAfter !== null && doneAfter.id === asked?.id && loaded > doneAfter.load;
  const optId = (key: string) => `${listId}-${key.replace(/[^a-zA-Z0-9_-]/g, "_")}`;

  const load = useCallback(() => void store.load(), [store]);

  const close = useCallback(
    (focus: boolean) => {
      scrollNext.current = false;
      onOpenChange(false);
      if (focus) back.current?.focus();
    },
    [onOpenChange, back],
  );

  useLayoutEffect(() => {
    if (!open) return;
    scrollNext.current = false;
    shownDraft.current = null;
    setQuery("");
    setHighlight(null);
    setChosen({});
  }, [open]);

  const draftKey = draft?.key ?? null;
  useLayoutEffect(() => {
    if (!open || !draftKey || shownDraft.current === draftKey) return;
    shownDraft.current = draftKey;
    scrollNext.current = true;
    setQuery("");
    setHighlight(draftKey);
  }, [open, draftKey]);

  useEffect(() => {
    if (!open) return;
    load();
    const away = () => {
      if (!editingNow.current) close(false);
    };
    window.addEventListener("blur", away);
    const release = holdKeys(() => true);
    return () => {
      window.removeEventListener("blur", away);
      release();
    };
  }, [open, load, close]);

  const isEditing = editing !== null;
  useLayoutEffect(() => {
    if (!open || isEditing) return;
    if (focusDescribe) describeFocus.current?.focus();
    else if (coarsePointer()) list.current?.focus();
    else search.current?.focus();
  }, [open, isEditing, focusDescribe]);

  useEffect(() => {
    if (isEditing) return;
    if (open && lit && (lit.key !== litCurrent || litDark !== dark)) painter.preview(lit.theme, litDark);
    else painter.restore();
  }, [open, isEditing, lit, litCurrent, litDark, dark, painter]);

  useEffect(() => () => painter.restore(), [painter]);

  useEffect(() => {
    if (!open) return;
    const timer = window.setInterval(store.refresh, DRAFT_POLL_MS);
    return () => window.clearInterval(timer);
  }, [open, store]);

  const askedId = asked?.id ?? null;
  useEffect(() => {
    if (!open || !askDone || !askedId) return;
    setDoneAfter({ id: askedId, load: store.reads });
    store.refresh();
  }, [open, askDone, askedId, store]);

  const litKey = lit?.key ?? null;
  useEffect(() => {
    if (!open || !litKey || !scrollNext.current) return;
    scrollNext.current = false;
    document.getElementById(optId(litKey))?.scrollIntoView?.({ block: "nearest" });
  });

  useOutside(open && !isEditing, wrap, () => close(false));

  const apply = useCallback(
    async (entry: ThemeEntry, stay = false, as: PickTarget = target): Promise<boolean> => {
      const touched = editorTouched.current;
      if (busy) return false;
      setBusy(true);
      const done = store.apply(entry, as, painter, dark, currentKey(active, targetMode(as, dark) === "dark"), stay);
      if (!stay) close(true);
      try {
        const { ok, ...notice } = await done;
        if (ok && stay && !editorBusy.current && editorTouched.current === touched) close(true);
        if (ok && entry.key === draftNow.current) setRequest(null);
        showToast(notice);
        return ok;
      } finally {
        setBusy(false);
      }
    },
    [busy, target, dark, active, painter, close, store, showToast],
  );

  const refocus = useCallback(() => {
    if (document.activeElement?.closest(".tp-toast")) back.current?.focus();
  }, [back]);

  const undo = useCallback(
    async (action: Undo) => {
      if (busy) return;
      refocus();
      setBusy(true);
      try {
        showToast(await store.undo(action, painter, dark));
      } finally {
        setBusy(false);
      }
    },
    [busy, dark, painter, store, showToast, refocus],
  );

  const customize = () => {
    if (!lit) return;
    const mode = targetMode(target, dark);
    setEditing({ target: editTarget(lit, mode), mode, pick: target, from: lit.id, n: ++edits.current });
  };

  const ask = async (text: string, basedOn: string | null, file: ThemeFile): Promise<boolean> => {
    setSending(true);
    setAskError("");
    try {
      const r = await themes.describe({ request: text, basedOn, theme: file });
      shownDraft.current = null;
      setRequest({ id: r.id ?? null, launch: r.request ?? null, thread: r.thread ?? null, link: r.link ?? null, at: r.since ?? r.at ?? new Date().toISOString().replace(/\.\d+Z$/, "Z"), text });
      return true;
    } catch (e) {
      setAskError(`Could not ask for the change: ${errorText(e)}`);
      return false;
    } finally {
      setSending(false);
    }
  };

  const applyDraft = async (shown: ThemeEntry) => {
    if (shown.key !== draftNow.current || editorWritingNow.current) return;
    await apply(shown, editingNow.current !== null);
  };

  const discardDraft = async (draft: ThemeEntry) => {
    if (!draft.id || busy || editorWritingNow.current || draft.key !== draftNow.current) return;
    setBusy(true);
    setAskError("");
    try {
      await store.discard(draft.id, draft.version ? { version: draft.version } : undefined);
      setHighlight(null);
      setRequest(null);
      showToast({ text: `Discarded the draft ${draft.name}.`, undo: null, fail: false });
    } catch (e) {
      setAskError(`Could not discard ${draft.name}: ${errorText(e)}`);
      load();
    } finally {
      setBusy(false);
    }
  };

  const describeBox = (basedOn: string | null, file: () => ThemeFile | null, mode: Appearance, focusRef?: typeof describeFocus, missing?: () => string) => (
    <DescribeBox
      focusRef={focusRef}
      request={request}
      draft={draft}
      dark={mode === "dark"}
      sending={sending}
      busy={busy || editorWriting}
      error={askError}
      notice={notice}
      answer={answered ? (asked?.answer ?? "") : null}
      onSend={async (text) => {
        const base = file();
        if (base) return ask(text, basedOn, base);
        if (missing) setAskError(missing());
        return false;
      }}
      onApply={(shown) => void applyDraft(shown)}
      onDiscard={(shown) => void discardDraft(shown)}
      onStop={() => {
        setAskError("");
        setRequest(null);
      }}
    />
  );

  const cancelEdit = useCallback(() => {
    setEditing(null);
    close(true);
  }, [close]);

  const editorSaved = useCallback(
    async (saved: ThemeSaved, session: Editing) => {
      store.touch();
      if (editingNow.current !== session) return void store.repaint();
      setBusy(true);
      const done = store.saved(saved, session.target, session.pick, painter, dark);
      setEditing(null);
      close(true);
      try {
        showToast(await done);
      } finally {
        setBusy(false);
      }
    },
    [dark, painter, store, close, showToast],
  );

  const editorDeleted = useCallback(
    async (deleted: ThemeDeleted, file: ThemeFile, session: Editing) => {
      store.touch();
      const mine = editingNow.current === session;
      if (mine) {
        setEditing(null);
        close(true);
      }
      showToast(await store.deleted(deleted, file, mine ? painter : null));
    },
    [close, showToast, painter, store],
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
    if (SWITCH_KEYS.has(e.key) && lit && !searching && (inSearch ? query === "" : e.target === list.current || e.target === pop.current)) {
      const next = sibling(lit, e.key === "ArrowRight" ? 1 : -1);
      if (!next) return;
      e.preventDefault();
      moveTo(next);
      return;
    }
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
    if (target) void apply(target, false, pickFor(target));
  };

  const sibling = (entry: ThemeEntry, step: number): ThemeEntry | null => {
    const group = searching ? undefined : packOfKey.get(entry.key);
    if (!group || group.variants.length < 2) return null;
    const at = group.variants.findIndex((v) => v.key === entry.key);
    return group.variants[(at + step + group.variants.length) % group.variants.length]!;
  };

  const moveTo = (next: ThemeEntry) => {
    const group = packOfKey.get(next.key);
    if (group) setChosen((c) => ({ ...c, [group.key]: next.key }));
    setHighlight(next.key);
  };

  const variants = (entry: ThemeEntry, group: PackGroup) => {
    const short = shortNames(group.variants.map((v) => v.name));
    const at = group.variants.findIndex((v) => v.key === entry.key);
    return (
      <>
        <span className="tp-variants" aria-hidden="true">
          {group.variants.map((v, i) => (
            <span
              key={v.key}
              className="tp-variant"
              data-palette-key={v.key}
              data-on={v.key === entry.key ? "" : undefined}
              onPointerEnter={() => setHighlight(v.key)}
              onClick={(e) => {
                e.stopPropagation();
                setChosen((c) => ({ ...c, [group.key]: v.key }));
                void apply(v, false, switchTarget(active, group, target));
              }}
            >
              {short[i]}
            </span>
          ))}
        </span>
        <span className="sr">{`, palette ${at + 1} of ${group.variants.length} of ${group.label} ${group.version}, Left and Right arrows switch`}</span>
      </>
    );
  };

  const option = (entry: ThemeEntry) => {
    const modes = currentModes(active, entry.key);
    const group = searching ? undefined : packOfKey.get(entry.key);
    const multi = group && group.variants.length > 1 ? group : null;
    const detail = entry.detail || (twins.has(entry.key) && entry.pack ? entry.pack.version : "");
    const name = (
      <span className="tp-name">
        <span className="tp-label">{entry.name}</span>
        {detail ? <span className="tp-detail">{detail}</span> : null}
      </span>
    );
    return (
      <div
        key={group ? group.key : `${entry.key}@${entry.version ?? ""}`}
        id={optId(entry.key)}
        role="option"
        className="tp-opt"
        aria-selected={entry.key === lit?.key}
        data-current={entry.key === currentKey(active, darkFor(entry)) ? "" : undefined}
        data-theme-key={entry.key}
        data-pack-key={group?.key}
        onPointerEnter={() => setHighlight((h) => (group?.variants.some((v) => v.key === h) ? h : entry.key))}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => void apply(entry, false, pickFor(entry))}
      >
        <Wireframe palette={entry.theme[darkFor(entry) ? "dark" : "light"]} />
        {multi ? (
          <span className="tp-text">
            {name}
            {variants(entry, multi)}
          </span>
        ) : (
          name
        )}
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
        ) : multi ? (
          <span className="tp-current" aria-hidden="true" />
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
  const litNext = lit ? sibling(lit, 1) : null;
  const editLabel = lit ? `${lit.group === "library" ? "Edit" : "Customize"} ${lit.baseName}…` : "Customize…";
  const base = lit ?? entries.find((e) => e.key === current) ?? null;
  const noBase = () => (library === null ? NOT_LOADED : "Could not ask for the change: pick a theme to change first.");
  useEffect(() => {
    if ((base || !open) && askError === NOT_LOADED) setAskError("");
  }, [base, open, askError]);

  return (
    <span className="tp" ref={wrap}>
      {opener ? null : (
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
        onClick={() => (!open ? onOpenChange(true) : editorBusy.current ? undefined : close(true))}
        />
      )}
      <Exits>
        {open && editing ? (
          <ThemeEditor
            key={`edit${editing.n}`}
            target={editing.target}
            startMode={editing.mode}
            takenIds={(library ?? []).map((t) => t.id)}
            themes={store.writer}
            painter={painter}
            onCancel={cancelEdit}
            onSaved={(saved) => void editorSaved(saved, editing)}
            onDeleted={(deleted, file) => void editorDeleted(deleted, file, editing)}
            onBusy={(b) => {
              editorBusy.current = b;
            }}
            onTouch={() => {
              editorTouched.current += 1;
            }}
            onWriting={editorWrites}
            locked={busy}
            describe={(file, mode) => describeBox(editing.from, () => file, mode)}
          />
        ) : open ? (
          <Layer
            key="pick"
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
                  setChosen({});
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
              {group("Your themes", mine, query.trim() && !loadError ? null : libraryNote)}
              {shown.length === 0 ? (
                <div role="presentation" className="tp-note">
                  No theme matches “{query.trim()}”.
                </div>
              ) : null}
            </div>
            {describeBox(base?.id ?? null, () => (base ? (base.file ?? seedFile(base.baseName, base.theme, targetMode(target, dark))) : null), targetMode(target, dark), describeFocus, noBase)}
            <div className="tp-foot">
              {onImport ? (
                <button
                  type="button"
                  className="pbtn quiet tp-import"
                  title="Import a theme…"
                  onClick={() => {
                    close(false);
                    onImport(back.current, target);
                  }}
                >
                  <span className="tp-foot-label">Import a theme…</span>
                </button>
              ) : null}
              {litNext && lit?.pack ? (
                <button type="button" className="pbtn quiet tp-next" aria-label={`Show the next palette of ${lit.pack.label}: ${litNext.name}`} title="Next palette" onClick={() => moveTo(litNext)}>
                  <span className="tp-foot-label">Next palette</span>
                </button>
              ) : null}
              <button type="button" className="pbtn tp-edit" title={editLabel} disabled={!lit || busy} onClick={customize}>
                <span className="tp-foot-label">{editLabel}</span>
              </button>
            </div>
          </Layer>
        ) : null}
      </Exits>
      {toast ? (
        <span className="tp-toast-dock">
          <span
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
