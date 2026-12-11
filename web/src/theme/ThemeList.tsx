import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import { Icon } from "../layout/icons";
import { downloadFile, editTarget, exportText } from "./editor";
import { errorText, restorable, type Notice, type ThemeLibrary, type Undo } from "./library";
import { createPainter, type ThemePainter } from "./paint";
import { currentKey, currentModes, entryModes, isApplied, MODES, targetMode, themeEntries, type Mode, type PickTarget, type ThemeEntry } from "./picker";
import { useOptionalPrefs } from "./PrefsContext";
import { resolveDark } from "./prefs";
import type { ThemeFile } from "./schema";
import { Segmented } from "./Segmented";
import { ThemeEditor } from "./ThemeEditor";
import { TARGET_OPTIONS, useSystemDark, type Editing } from "./ThemePicker";
import { Wireframe } from "./Wireframe";
import "./picker.css";
import "./import.css";
import "./list.css";

const MODE_WORD: Record<Mode, string> = { light: "Light", dark: "Dark" };

function modesWord(modes: readonly Mode[]): string {
  return modes.length === MODES.length ? "Light and dark" : MODE_WORD[modes[0]!];
}

function currentWord(modes: readonly Mode[]): string {
  if (modes.length === MODES.length) return "Current";
  return `Current for ${modes[0]} mode`;
}

interface Shown extends Notice {
  seq: number;
}

export interface ThemeListProps {
  library: ThemeLibrary;
  active: boolean;
  painter?: ThemePainter;
  children?: (suspended: boolean) => ReactNode;
}

export function ThemeList({ library, active: shown, painter: given, children }: ThemeListProps) {
  const [painter] = useState(() => given ?? createPainter());
  const prefsControl = useOptionalPrefs();
  const skin = prefsControl?.prefs.skin ?? "dispatch";
  const systemDark = useSystemDark();
  const dark = prefsControl ? resolveDark(prefsControl.prefs.theme, systemDark) : systemDark;
  const { themes: stored, active, loadError } = useSyncExternalStore(library.subscribe, library.snapshot);
  const [target, setTarget] = useState<PickTarget>("both");
  const [editing, setEditing] = useState<Editing | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Shown | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const editorBusy = useRef(false);
  const editingNow = useRef<Editing | null>(null);
  editingNow.current = editing;
  const seq = useRef(0);
  const back = useRef<string | null>(null);
  const deleteBack = useRef<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const uid = useId();

  useEffect(() => {
    if (shown) void library.load();
    else if (!editorBusy.current) setEditing(null);
  }, [shown, library]);

  useEffect(() => {
    if (!editing) painter.restore();
  }, [editing, painter]);

  useEffect(
    () => () => {
      editingNow.current = null;
      painter.restore();
    },
    [painter],
  );

  useLayoutEffect(() => {
    const key = back.current;
    if (editing || !key) return;
    back.current = null;
    const row = root.current?.querySelector<HTMLElement>(`[data-theme-key="${CSS.escape(key)}"]`);
    (row?.querySelector<HTMLElement>(".tl-edit") ?? root.current?.querySelector<HTMLElement>(".tl-head"))?.focus();
  }, [editing]);

  useLayoutEffect(() => {
    const key = confirming ?? deleteBack.current;
    deleteBack.current = null;
    if (!key) return;
    const row = root.current?.querySelector<HTMLElement>(`[data-theme-key="${CSS.escape(key)}"]`);
    row?.querySelector<HTMLElement>(confirming ? ".tl-keep" : ".tl-delete")?.focus();
  }, [confirming]);

  const say = useCallback((n: Notice) => {
    seq.current += 1;
    setNotice({ ...n, seq: seq.current });
  }, []);

  const entries = themeEntries(skin, stored ?? []);
  const mode = targetMode(target, dark);
  const current = currentKey(active, mode === "dark");

  const apply = async (entry: ThemeEntry) => {
    if (busy) return;
    setBusy(true);
    try {
      say(await library.apply(entry, target, painter, dark, current));
    } finally {
      setBusy(false);
    }
  };

  const undo = async (action: Undo) => {
    if (busy) return;
    setBusy(true);
    try {
      say(await library.undo(action, painter, dark));
    } finally {
      setBusy(false);
    }
  };

  const keep = (entry: ThemeEntry) => {
    deleteBack.current = entry.key;
    setConfirming(null);
  };

  const remove = async (entry: ThemeEntry, sure: boolean) => {
    const { id, file } = entry;
    if (busy || !id || !file) return;
    if (!sure && !restorable(id, file)) {
      setConfirming(entry.key);
      return;
    }
    setConfirming(null);
    setBusy(true);
    back.current = null;
    try {
      const deleted = await library.track(() => library.writer.remove(id, entry.version ? { version: entry.version } : undefined));
      say(await library.deleted(deleted, file, painter));
      root.current?.querySelector<HTMLElement>(".tl-head")?.focus();
    } catch (e) {
      say({ text: `Could not delete ${entry.name}: ${errorText(e)}`, undo: null, fail: true });
    } finally {
      setBusy(false);
    }
  };

  const edit = (entry: ThemeEntry) => {
    back.current = entry.key;
    setNotice(null);
    setEditing({ target: editTarget(entry, mode), mode, pick: target, from: entry.id });
  };

  const exportEntry = (entry: ThemeEntry) => {
    if (entry.id && entry.file) downloadFile(`${entry.id}.json`, exportText(entry.file));
  };

  const editorSaved = async (saved: ThemeSaved, session: Editing) => {
    library.touch();
    if (editingNow.current !== session) return void library.repaint();
    setBusy(true);
    const done = library.saved(saved, session.target, session.pick, painter, dark);
    setEditing(null);
    try {
      say(await done);
    } finally {
      setBusy(false);
    }
  };

  const editorDeleted = async (deleted: ThemeDeleted, file: ThemeFile, session: Editing) => {
    library.touch();
    const mine = editingNow.current === session;
    if (mine) {
      back.current = null;
      setEditing(null);
    }
    say(await library.deleted(deleted, file, mine ? painter : null));
    if (mine) root.current?.querySelector<HTMLElement>(".tl-head")?.focus();
  };

  const row = (entry: ThemeEntry) => {
    const now = currentModes(active, entry.key);
    const own = entry.group === "library";
    return (
      <li key={entry.key} className="tl-row" data-theme-key={entry.key} data-current={now.length ? "" : undefined}>
        <Wireframe palette={entry.theme[mode]} />
        <span className="tl-text">
          <span className="tl-name">
            {entry.name}
            {entry.detail ? <span className="tp-detail">{entry.detail}</span> : null}
          </span>
          <span className="tl-tags">
            <span className="tl-tag" title="Modes this theme sets its own colors for">
              {modesWord(entryModes(entry))}
            </span>
            {now.length ? (
              <span className="tl-tag is-current">
                <Icon name="clear" small />
                {currentWord(now)}
              </span>
            ) : null}
          </span>
        </span>
        <span className="tl-acts">
          <button type="button" className="pbtn" aria-label={`Apply ${entry.name}`} disabled={busy || isApplied(active, entry.key, target)} onClick={() => void apply(entry)}>
            Apply
          </button>
          <button type="button" className="pbtn quiet tl-edit" aria-label={`${own ? "Edit" : "Customize"} ${entry.name}`} aria-disabled={busy || undefined} onClick={() => busy || edit(entry)}>
            {own ? "Edit" : "Customize"}
          </button>
          {entry.id && entry.file ? (
            <button type="button" className="pbtn quiet" aria-label={`Export ${entry.name}`} onClick={() => exportEntry(entry)}>
              Export
            </button>
          ) : null}
          {own && confirming !== entry.key ? (
            <button type="button" className="pbtn quiet tl-delete" aria-label={`Delete ${entry.name}`} disabled={busy} onClick={() => void remove(entry, false)}>
              Delete
            </button>
          ) : null}
        </span>
        {own && confirming === entry.key ? (
          <span className="tl-confirm" role="group" aria-label={`Delete ${entry.name} for good?`}>
            <span className="tl-warn" role="alert">
              {entry.name} no longer passes the board's checks, so Undo cannot bring it back. Export it first to keep a copy.
            </span>
            <span className="tl-acts">
              <button type="button" className="pbtn tl-keep" aria-label={`Keep ${entry.name}`} onClick={() => keep(entry)}>
                Keep it
              </button>
              <button type="button" className="pbtn quiet tl-delete" aria-label={`Delete ${entry.name} for good`} disabled={busy} onClick={() => void remove(entry, true)}>
                Delete for good
              </button>
            </span>
          </span>
        ) : null}
      </li>
    );
  };

  const mine = entries.filter((e) => e.group === "library");
  const builtins = entries.filter((e) => e.group !== "library");
  const mineHead = `${uid}-mine`;
  const builtinHead = `${uid}-builtin`;

  return (
    <div className="tl" ref={root}>
      {editing ? (
        <ThemeEditor
          target={editing.target}
          startMode={editing.mode}
          takenIds={(stored ?? []).map((t) => t.id)}
          themes={library.writer}
          painter={painter}
          onCancel={() => {
            painter.restore();
            setEditing(null);
          }}
          onSaved={(saved) => void editorSaved(saved, editing)}
          onDeleted={(deleted, file) => void editorDeleted(deleted, file, editing)}
          onBusy={(b) => {
            editorBusy.current = b;
          }}
          paused={!shown}
        />
      ) : (
        <div className="tl-lib">
          <div className="tl-top">
            <p className="meta">The board's theme for every browser. Apply sets it for both modes, or for light or dark mode alone.</p>
            <Segmented legend="Apply to" options={TARGET_OPTIONS} value={target} onChange={setTarget} />
          </div>
          {notice ? (
            <div className={`ti-status${notice.fail ? " is-fail" : ""}`} role={notice.fail ? "alert" : "status"}>
              <span key={notice.seq}>{notice.text}</span>
              {notice.undo ? (
                <button type="button" className="pbtn" disabled={busy} onClick={() => notice.undo && void undo(notice.undo)}>
                  Undo
                </button>
              ) : null}
            </div>
          ) : null}
          <section className="tl-group" aria-labelledby={mineHead}>
            <h4 id={mineHead} className="tl-head" tabIndex={-1}>
              Your themes
            </h4>
            {stored === null && !loadError ? <p className="meta">Loading your themes…</p> : null}
            {loadError ? (
              <p className="ti-status is-fail">
                Could not load your themes: {loadError}{" "}
                <button type="button" className="pbtn quiet" onClick={() => void library.load()}>
                  Retry
                </button>
              </p>
            ) : null}
            {stored !== null && mine.length === 0 ? <p className="meta">No themes of your own yet. Import one below, or customize a built-in theme.</p> : null}
            {mine.length ? (
              <ul className="tl-list" aria-labelledby={mineHead}>
                {mine.map(row)}
              </ul>
            ) : null}
          </section>
          <section className="tl-group" aria-labelledby={builtinHead}>
            <h4 id={builtinHead}>Built-in</h4>
            <ul className="tl-list" aria-labelledby={builtinHead}>
              {builtins.map(row)}
            </ul>
          </section>
        </div>
      )}
      <div className="tl-more" hidden={editing !== null}>
        {children?.(editing !== null)}
      </div>
    </div>
  );
}
