import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { BoardThemes } from "../api/generated/BoardThemes";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemePicked } from "../api/generated/ThemePicked";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { Ask } from "../panes/activity";
import type { ThemeChoice, ThemeClient, ThemeGuard, ThemeVersions } from "../api/themes";
import { Icon } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { useOutside } from "../shell/popover";
import type { ActiveTheme } from "../api/generated/ActiveTheme";
import { holdKeys } from "../shell/keys";
import { DescribeBox, type DescribeRequest } from "./DescribeBox";
import { editTarget, seedFile, type EditTarget } from "./editor";
import type { Appearance } from "./generate";
import { createPainter, paintedRev, swapSheet, type ThemePainter } from "./paint";
import { choiceFor, currentKey, currentModes, DEFAULT_KEY, draftsOf, draftSince, filterEntries, modeOf, moveHighlight, pickWord, targetMode, themeEntries, ownVersion, undoFor, versionsOf, type PickTarget, type ThemeEntry } from "./picker";
import { resolveDark, serverTheme, type Prefs, type PrefsPatch } from "./prefs";
import { resolveTheme } from "./resolve";
import type { ThemeFile } from "./schema";
import { MODE_OPTIONS, Segmented, type SegmentOption } from "./Segmented";
import { ThemeEditor } from "./ThemeEditor";
import { Wireframe } from "./Wireframe";
import "../panes/needs.css";
import "../shell/toast.css";
import "./picker.css";
import "./import.css";

export const TOAST_MS = 8000;
const READ_GIVE_UP_MS = 10_000;
export const DRAFT_POLL_MS = 3000;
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

interface Undo {
  choice: ThemeChoice | null;
  versions?: ThemeVersions;
  restore?: { id: string; file: ThemeFile; guard: ThemeGuard };
}

interface Editing {
  target: EditTarget;
  mode: Appearance;
  pick: PickTarget;
  from: string | null;
}

interface Toast {
  seq: number;
  text: string;
  undo: Undo | null;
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
  asks?: readonly Ask[];
  prefs: Prefs;
  setPrefs: (patch: PrefsPatch) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onImport?: (from: HTMLElement | null) => void;
  painter?: ThemePainter;
}

type Settled = { saved: ThemePicked; paintError: string | null };

const NAV_KEYS = new Set(["ArrowDown", "ArrowUp", "Home", "End", "Enter"]);

export function ThemePicker({ themes, asks, prefs, setPrefs, open, onOpenChange, onImport, painter: given }: ThemePickerProps) {
  const [painter] = useState(() => given ?? createPainter());
  const dark = resolveDark(prefs.theme, useSystemDark());
  const [active, setActive] = useState<ActiveTheme>(() => serverTheme());
  const [target, setTarget] = useState<PickTarget>("both");
  const [editing, setEditing] = useState<Editing | null>(null);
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
  const [library, setLibrary] = useState<readonly StoredTheme[] | null>(null);
  const [loadError, setLoadError] = useState("");
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [toast, showToast, holdToast] = useToast();
  const [request, setRequest] = useState<DescribeRequest | null>(null);
  const [sending, setSending] = useState(false);
  const [askError, setAskError] = useState("");
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();
  const popId = useId();
  const loads = useRef(0);
  const writes = useRef(0);
  const inflight = useRef(0);
  const wantRepaint = useRef(false);
  const mounted = useRef(true);
  const repaintNow = useRef<() => void>(() => undefined);
  const writeDone = useCallback(() => {
    inflight.current -= 1;
    if (inflight.current === 0 && wantRepaint.current) repaintNow.current();
  }, []);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      editingNow.current = null;
    };
  }, []);
  const scrollNext = useRef(false);
  const shownDraft = useRef<string | null>(null);
  const draftNow = useRef<string | null>(null);

  const entries = useMemo(() => themeEntries(prefs.skin, library ?? []), [prefs.skin, library]);
  const shown = useMemo(() => filterEntries(entries, query), [entries, query]);
  const pickDark = targetMode(target, dark) === "dark";
  const current = currentKey(active, pickDark);
  const lit = shown.find((e) => e.key === highlight) ?? (query.trim() ? shown[0] : shown.find((e) => e.key === current)) ?? null;
  const draft = request ? draftSince(entries, request.at) : null;
  const notice = useMemo(() => (request ? [] : draftsOf(entries)), [request, entries]);
  draftNow.current = draft?.key ?? null;
  const asked = request ? (asks?.find((a) => (request.id !== null && a.id === request.id) || (request.launch !== null && a.request === request.launch)) ?? null) : null;
  const askDone = asked !== null && asked.status !== "running" && asked.status !== "waiting";
  const [loaded, setLoaded] = useState(0);
  const [doneAfter, setDoneAfter] = useState<{ id: string; load: number } | null>(null);
  const answered = askDone && doneAfter !== null && doneAfter.id === asked?.id && loaded > doneAfter.load;
  const optId = (key: string) => `${listId}-${key.replace(/[^a-zA-Z0-9_-]/g, "_")}`;

  const load = useCallback((): Promise<void> => {
    const n = ++loads.current;
    const asOf = writes.current;
    const during = inflight.current > 0;
    setLoadError("");
    return themes.list().then(
      (got) => {
        if (n !== loads.current) return;
        if (during || inflight.current > 0 || asOf !== writes.current) {
          setLibrary((lib) => lib ?? got.themes);
          return repaintNow.current();
        }
        setLibrary(got.themes);
        setLoaded(n);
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

  const reading = useRef<Promise<void> | null>(null);
  const readAgain = useRef(false);
  const refresh = useCallback(() => {
    if (reading.current) {
      readAgain.current = true;
      return;
    }
    const run = (): Promise<void> => {
      const read = load();
      const n = loads.current;
      let timer = 0;
      const gaveUp = new Promise<void>((done) => {
        timer = window.setTimeout(() => {
          if (loads.current === n) loads.current += 1;
          done();
        }, READ_GIVE_UP_MS);
      });
      return Promise.race([read.finally(() => window.clearTimeout(timer)), gaveUp]).then(() => {
        if (!readAgain.current) {
          reading.current = null;
          return;
        }
        readAgain.current = false;
        return run();
      });
    };
    reading.current = run();
  }, [load]);

  const close = useCallback(
    (focus: boolean) => {
      scrollNext.current = false;
      onOpenChange(false);
      if (focus) btn.current?.focus();
    },
    [onOpenChange],
  );

  useLayoutEffect(() => {
    if (!open) return;
    scrollNext.current = false;
    shownDraft.current = null;
    setQuery("");
    setHighlight(null);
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
    if (coarsePointer()) list.current?.focus();
    else search.current?.focus();
  }, [open, isEditing]);

  useEffect(() => {
    if (isEditing) return;
    if (open && lit && (lit.key !== current || pickDark !== dark)) painter.preview(lit.theme, pickDark);
    else painter.restore();
  }, [open, isEditing, lit, current, pickDark, dark, painter]);

  useEffect(() => () => painter.restore(), [painter]);

  useEffect(() => {
    if (!open) return;
    const timer = window.setInterval(refresh, DRAFT_POLL_MS);
    return () => window.clearInterval(timer);
  }, [open, refresh]);

  const askedId = asked?.id ?? null;
  useEffect(() => {
    if (!open || !askDone || !askedId) return;
    setDoneAfter({ id: askedId, load: loads.current });
    refresh();
  }, [open, askDone, askedId, refresh]);

  const litKey = lit?.key ?? null;
  useEffect(() => {
    if (!open || !litKey || !scrollNext.current) return;
    scrollNext.current = false;
    document.getElementById(optId(litKey))?.scrollIntoView?.({ block: "nearest" });
  });

  useOutside(open && !isEditing, wrap, () => close(false));

  const settle = useCallback(
    async (choice: ThemeChoice, versions?: ThemeVersions): Promise<Settled> => {
      writes.current += 1;
      inflight.current += 1;
      try {
        const saved = await themes.pick(choice, versions);
        setActive(saved.active);
        try {
          await painter.commit(saved.rev, saved.active);
          return { saved, paintError: null };
        } catch (e) {
          return { saved, paintError: errorText(e) };
        }
      } finally {
        writeDone();
      }
    },
    [themes, painter, writeDone],
  );

  const apply = useCallback(
    async (entry: ThemeEntry, stay = false): Promise<boolean> => {
      const touched = editorTouched.current;
      if (busy) return false;
      setBusy(true);
      if (!stay) {
        painter.hold(pickDark === dark && entry.key !== current ? entry.theme : null, dark);
        close(true);
      }
      const word = pickWord(target);
      try {
        const { saved, paintError } = await settle(choiceFor(entry.id, target), versionsOf(entry));
        if (stay && !editorBusy.current && editorTouched.current === touched) close(true);
        if (entry.key === draftNow.current) setRequest(null);
        const undo = undoFor(saved.previous, target, saved.previousVersions);
        if (paintError) showToast({ text: `${word} ${entry.name} is saved, but ${paintError}. Reload the page to see it.`, undo, fail: true });
        else showToast({ text: `${word}: ${entry.name}.`, undo, fail: false });
        return true;
      } catch (e) {
        if (!stay) painter.release();
        showToast({ text: `Could not switch the theme: ${errorText(e)}`, undo: null, fail: true });
        return false;
      } finally {
        setBusy(false);
      }
    },
    [busy, target, pickDark, dark, current, painter, close, settle, showToast],
  );

  const refocus = useCallback(() => {
    if (document.activeElement?.closest(".tp-toast")) btn.current?.focus();
  }, []);

  const paintSaved = useCallback(
    async (saved: { active: ActiveTheme; rev: string | null }): Promise<string | null> => {
      setActive(saved.active);
      try {
        await painter.commit(saved.rev, saved.active);
        return null;
      } catch (e) {
        return errorText(e);
      }
    },
    [painter],
  );

  const repaintFromBoard = useCallback(async (): Promise<void> => {
    wantRepaint.current = true;
    if (!mounted.current || inflight.current > 0) return;
    wantRepaint.current = false;
    const seen = writes.current;
    let fresh: BoardThemes;
    try {
      fresh = await themes.list();
    } catch {
      return;
    }
    if (!mounted.current) return;
    if (writes.current !== seen || inflight.current > 0) return void repaintFromBoard();
    setLibrary(fresh.themes);
    const installed = await swapSheet(document, fresh.rev, fresh.active).catch(() => false);
    if (installed && mounted.current && writes.current === seen && inflight.current === 0) setActive(fresh.active);
  }, [themes]);
  repaintNow.current = () => void repaintFromBoard();

  const keep = useCallback((stored: StoredTheme) => setLibrary((lib) => (lib ? [...lib.filter((t) => t.id !== stored.id), stored] : [stored])), []);

  const restoreFile = useCallback(
    async (id: string, file: ThemeFile, guard: ThemeGuard): Promise<ThemeSaved> => {
      writes.current += 1;
      inflight.current += 1;
      try {
        const saved = await themes.save(id, file, guard);
        keep(saved.theme);
        return saved;
      } finally {
        writeDone();
      }
    },
    [themes, keep, writeDone],
  );

  const undo = useCallback(
    async (action: Undo) => {
      if (busy) return;
      refocus();
      setBusy(true);
      painter.hold(null, dark);
      let restored: ThemeSaved | null = null;
      let versions = action.versions;
      try {
        if (action.restore) restored = await restoreFile(action.restore.id, action.restore.file, action.restore.guard);
        const back = restored;
        if (back && ownVersion(versions, back.theme.id) !== undefined) versions = { ...versions, [back.theme.id]: back.theme.version };
        const paintError = action.choice ? (await settle(action.choice, versions)).paintError : back ? await paintSaved(back) : null;
        if (paintError) showToast({ text: `The previous theme is saved, but ${paintError}. Reload the page to see it.`, undo: null, fail: true });
        else showToast({ text: "Restored the previous theme.", undo: null, fail: false });
      } catch (e) {
        painter.release();
        const again = restored ? { choice: action.choice, ...(versions ? { versions } : {}) } : action;
        showToast({ text: `Could not restore the previous theme: ${errorText(e)}`, undo: again, fail: true });
      } finally {
        setBusy(false);
      }
    },
    [busy, dark, painter, settle, showToast, refocus, restoreFile, paintSaved],
  );

  const customize = () => {
    if (!lit) return;
    const mode = targetMode(target, dark);
    setEditing({ target: editTarget(lit, mode), mode, pick: target, from: lit.id });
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
    writes.current += 1;
    inflight.current += 1;
    try {
      await themes.remove(draft.id, draft.version ? { version: draft.version } : undefined, { draft: true });
      setLibrary((lib) => (lib ? lib.filter((t) => t.id !== draft.id) : lib));
      setHighlight(null);
      setRequest(null);
      showToast({ text: `Discarded the draft ${draft.name}.`, undo: null, fail: false });
    } catch (e) {
      setAskError(`Could not discard ${draft.name}: ${errorText(e)}`);
      load();
    } finally {
      writeDone();
      setBusy(false);
    }
  };

  const describeBox = (basedOn: string | null, file: () => ThemeFile | null, mode: Appearance) => (
    <DescribeBox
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
        return base ? ask(text, basedOn, base) : false;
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
      writes.current += 1;
      if (editingNow.current !== session) return void repaintFromBoard();
      keep(saved.theme);
      const { target: edited, pick } = session;
      const before = edited.id ? { id: edited.id, file: edited.file, guard: { version: saved.theme.version } } : undefined;
      const name = saved.theme.name;
      setBusy(true);
      painter.hold(targetMode(pick, dark) === modeOf(dark) ? resolveTheme(saved.theme.file as ThemeFile) : null, dark);
      setEditing(null);
      close(true);
      const word = pickWord(pick);
      try {
        const { saved: picked, paintError } = await settle(choiceFor(saved.theme.id, pick), { [saved.theme.id]: saved.theme.version });
        const undo = { ...undoFor(picked.previous, pick, picked.previousVersions), ...(before ? { restore: before } : {}) };
        if (paintError) showToast({ text: `${word} ${name} is saved, but ${paintError}. Reload the page to see it.`, undo, fail: true });
        else showToast({ text: `${word}: ${name}, saved to your themes.`, undo, fail: false });
      } catch (e) {
        const paintError = await paintSaved(saved);
        const tail = paintError ? ` Reload the page to see it: ${paintError}.` : "";
        showToast({ text: `${name} is saved, but could not switch to it: ${errorText(e)}.${tail}`, undo: before ? { choice: null, restore: before } : null, fail: true });
      } finally {
        setBusy(false);
      }
    },
    [dark, painter, keep, close, settle, showToast, paintSaved, repaintFromBoard],
  );

  const editorDeleted = useCallback(
    async (deleted: ThemeDeleted, file: ThemeFile, session: Editing) => {
      writes.current += 1;
      setLibrary((lib) => (lib ? lib.filter((t) => t.id !== deleted.deleted) : lib));
      const mine = editingNow.current === session;
      if (mine) {
        setEditing(null);
        close(true);
      }
      const paintError = mine ? await paintSaved(deleted) : (void repaintFromBoard(), null);
      const undo = { choice: null, restore: { id: deleted.deleted, file, guard: { create: true as const } } };
      if (paintError) showToast({ text: `Deleted ${file.name}, but ${paintError}. Reload the page to see the board's theme.`, undo, fail: true });
      else showToast({ text: `Deleted ${file.name}.`, undo, fail: false });
    },
    [close, showToast, paintSaved, repaintFromBoard],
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
        key={`${entry.key}@${entry.version ?? ""}`}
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
  const base = lit ?? entries.find((e) => e.key === current) ?? null;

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
        onClick={() => (!open ? onOpenChange(true) : editorBusy.current ? undefined : close(true))}
      />
      {open && editing ? (
        <ThemeEditor
          target={editing.target}
          startMode={editing.mode}
          takenIds={(library ?? []).map((t) => t.id)}
          themes={themes}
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
          {describeBox(base?.id ?? null, () => (base ? (base.file ?? seedFile(base.baseName, base.theme, targetMode(target, dark))) : null), targetMode(target, dark))}
          <div className="tp-foot">
            {onImport ? (
              <button
                type="button"
                className="pbtn quiet tp-import"
                onClick={() => {
                  close(false);
                  onImport(btn.current);
                }}
              >
                Import a theme…
              </button>
            ) : null}
            <button type="button" className="pbtn" disabled={!lit || busy} onClick={customize}>
              {lit ? `${lit.group === "library" ? "Edit" : "Customize"} ${lit.baseName}…` : "Customize…"}
            </button>
          </div>
        </div>
      ) : null}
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
