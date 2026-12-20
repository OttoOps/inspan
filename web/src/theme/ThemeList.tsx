import { useEffect, useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode, type Ref } from "react";
import { createPortal } from "react-dom";
import { ThemeNotice, useThemeNotice } from "./ThemeNotice";
import { isApiError } from "../api/errors";
import type { OpenVsxInstall } from "../api/generated/OpenVsxInstall";
import type { ActiveTheme } from "../api/generated/ActiveTheme";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { OpenVsxClient, ThemeSessionClient } from "../api/themes";
import { Icon } from "../layout/icons";
import { revealGroup, SectionLinks } from "../settings/SectionLinks";
import { SectionSummary } from "../settings/SectionSummary";
import { downloadFile, editTarget, exportText, seedFile } from "./editor";
import { installSources, keepBoth, nextName, openVsxError, prepare, problemLine, savedPalette, type Palette } from "./import/flow";
import { errorText, restorable, type ThemeLibrary, type Undo } from "./library";
import { createPainter, type ThemePainter } from "./paint";
import { splitExtension } from "./pack";
import {
  currentKey,
  groupPacks,
  heldVariant,
  isApplied,
  isPack,
  MODES,
  packModes,
  shortNames,
  shownVariant,
  switchTarget,
  targetMode,
  themeEntries,
  type Mode,
  type PackGroup,
  type PickTarget,
  type ThemeEntry,
} from "./picker";
import { useOptionalPrefs } from "./PrefsContext";
import { resolveDark, SKIN_WORD } from "./prefs";
import type { ThemeFile } from "./schema";
import { Segmented } from "./Segmented";
import { ThemeChat, useThemeSessions, type ChatBase } from "./ThemeChat";
import { ThemeRow } from "./ThemeRow";
import { ThemeEditor } from "./ThemeEditor";
import { TARGET_OPTIONS, useSystemDark, type Editing } from "./ThemePicker";
import { BoardPreview, Wireframe } from "./Wireframe";
import "./picker.css";
import "./import.css";
import "./list.css";

const MODE_WORD: Record<Mode, string> = { light: "Light", dark: "Dark" };

function savedLabel(mine: readonly ThemeEntry[]) {
  if (!mine.length) return "None saved";
  if (mine.length === 1) return `1 saved · ${mine[0]!.name}`;
  return `${mine.length} saved`;
}

function showTheme(root: HTMLElement | null, key: string, fromPreview = false) {
  const row = root?.querySelector<HTMLElement>(`[data-theme-key="${CSS.escape(key)}"]`);
  const summary = fromPreview && row?.querySelector<HTMLElement>(".tl-choice > summary");
  const target = summary || row?.querySelector<HTMLElement>(".tl-edit") || root?.querySelector<HTMLElement>(".tl-saved > summary");
  if (!target) return;
  revealGroup(target);
  target.focus({ preventScroll: true });
  (row ?? target).scrollIntoView?.({ block: "nearest" });
}

function saveEffect({ pick, target }: Editing, active: ActiveTheme): string {
  if (pick === "both") return "Saving applies this theme to both modes for everyone.";
  const other = pick === "light" ? "dark" : "light";
  if (target.id && active[other] === target.id) {
    return `Saving changes both modes for everyone. The ${other} theme uses this file too.`;
  }
  return `Saving applies this theme to ${pick} mode for everyone.`;
}

function packCurrentWord(active: ActiveTheme, group: PackGroup): string {
  const held = packModes(active, group).map((m) => [m, heldVariant(active, group, m)!.name] as const);
  if (held.length === MODES.length && held[0]![1] === held[1]![1]) return `Current: ${held[0]![1]}`;
  return held.map(([m, name]) => `Current for ${m} mode: ${name}`).join(", ");
}

const paletteWord = (n: number) => (n === 1 ? "1 palette saved" : `${n} palettes saved`);

const packName = (group: PackGroup) => `${group.label} ${group.version}`;

const conflict = (e: unknown) => isApiError(e) && e.status === 412;

type Fetched = { state: "loading" } | { state: "failed"; error: string } | { state: "ready"; installed: OpenVsxInstall };

export type ThemeSearch = (label: string, go: () => void) => void;

export interface ThemeListProps {
  library: ThemeLibrary;
  openVsx?: OpenVsxClient;
  active: boolean;
  painter?: ThemePainter;
  sessions?: ThemeSessionClient;
  importFocus?: number;
  initialTarget?: PickTarget;
  deferSearch?: Ref<ThemeSearch>;
  feedbackHost?: HTMLElement | null;
  children?: (suspended: boolean, target: PickTarget) => ReactNode;
}

export function ThemeList({ library, openVsx, active: shown, painter: given, sessions, importFocus = 0, initialTarget = "both", deferSearch, feedbackHost, children }: ThemeListProps) {
  const [painter] = useState(() => given ?? createPainter());
  const [chatPainter] = useState(() => createPainter());
  const [showChat, setShowChat] = useState(false);
  const [showImport, setShowImport] = useState(false);
  const [chatSession, setChatSession] = useState<string | null>(null);
  const liveSessions = useThemeSessions();
  const prefsControl = useOptionalPrefs();
  const skin = prefsControl?.prefs.skin ?? "dispatch";
  const systemDark = useSystemDark();
  const dark = prefsControl ? resolveDark(prefsControl.prefs.theme, systemDark) : systemDark;
  const { themes: stored, active, loadError } = useSyncExternalStore(library.subscribe, library.snapshot);
  const [target, setTarget] = useState<PickTarget>(initialTarget);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [destination, setDestination] = useState<{ label: string; go: () => void } | null>(null);
  const prompt = useRef<HTMLSpanElement>(null);
  const touched = useRef(false);
  const [busy, setBusy] = useState(false);
  const { notice, say, clear: clearNotice } = useThemeNotice(library);
  const [detachedRow, setDetachedRow] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [opened, setOpened] = useState<ReadonlySet<string>>(() => new Set());
  const [fetched, setFetched] = useState<Readonly<Record<string, Fetched>>>({});
  const alive = useRef(true);
  const fetches = useRef(new Map<string, AbortController>());
  const editorBusy = useRef(false);
  const editingNow = useRef<Editing | null>(null);
  editingNow.current = editing;
  const back = useRef<string | null>(null);
  const deleteBack = useRef<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const uid = useId();
  const importRequest = useRef(0);

  useImperativeHandle(shown && (editing || destination) ? deferSearch : null, () => (label, go) => {
    if (!editing) {
      setDestination(null);
      return go();
    }
    setDestination({ label, go });
    if (!touched.current && !editorBusy.current) setEditing(null);
  }, [editing]);

  const noticeRow = notice?.row;
  const detached = !!noticeRow && noticeRow === detachedRow;
  useLayoutEffect(() => {
    const box = root.current;
    if (!box || !noticeRow) return;
    const key = CSS.escape(noticeRow);
    const place = (event?: Event) => {
      const row = box.querySelector(`[data-theme-key="${key}"], [data-pack-key="${key}"]`);
      if (!row || row.closest("details:not([open])") || destination) {
        setDetachedRow(noticeRow);
      } else if (!event && document.activeElement !== document.body) {
        setDetachedRow(row.contains(document.activeElement) ? null : noticeRow);
      }
    };
    place();
    box.addEventListener("toggle", place, true);
    return () => box.removeEventListener("toggle", place, true);
  }, [noticeRow, notice?.seq, opened, stored, destination]);

  useLayoutEffect(() => {
    if (!shown || !detached || !feedbackHost) return;
    const panel = root.current?.closest(".conf-panels, #settings-models");
    if (!panel) return;
    const observer = new ResizeObserver(() => {
      const focus = document.activeElement;
      if (focus && root.current?.contains(focus)) focus.scrollIntoView?.({ block: "nearest" });
    });
    observer.observe(panel);
    return () => observer.disconnect();
  }, [shown, detached, feedbackHost]);

  useLayoutEffect(() => {
    if (!destination) return;
    if (!shown) setDestination(null);
    else if (editing) prompt.current?.focus();
    else if (!busy) {
      setDestination(null);
      destination.go();
    }
  }, [destination, shown, editing, busy]);

  useEffect(() => {
    if (!shown || editing || !importFocus || importRequest.current === importFocus) return;
    const input = root.current?.querySelector<HTMLInputElement>(".ti-search");
    if (!input) return;
    importRequest.current = importFocus;
    revealGroup(input);
    input.focus();
  }, [shown, editing, importFocus]);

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

  useEffect(() => {
    alive.current = true;
    const running = fetches.current;
    return () => {
      alive.current = false;
      for (const ctl of running.values()) ctl.abort();
      running.clear();
    };
  }, []);

  useLayoutEffect(() => {
    const key = back.current;
    if (editing || !key) return;
    back.current = null;
    if (!destination) showTheme(root.current, key);
  }, [editing, opened, destination]);

  useLayoutEffect(() => {
    const key = confirming ?? deleteBack.current;
    deleteBack.current = null;
    if (!key) return;
    const row = root.current?.querySelector<HTMLElement>(`[data-theme-key="${CSS.escape(key)}"]`);
    row?.querySelector<HTMLElement>(confirming ? ".tl-keep" : ".tl-delete")?.focus();
  }, [confirming]);

  const entries = useMemo(() => themeEntries(skin, stored ?? []), [skin, stored]);
  const pending = useMemo(() => {
    const themes = stored ?? [];
    const out = new Map<string, Palette[]>();
    for (const [key, got] of Object.entries(fetched)) {
      if (got.state !== "ready") continue;
      const sources = installSources(got.installed).filter((source) => !savedPalette(themes, source));
      out.set(
        key,
        sources.map((source) => ({ label: source.name ?? got.installed.displayName, source, prepared: prepare(source, themes) })),
      );
    }
    return out;
  }, [fetched, stored]);
  const mode = targetMode(target, dark);

  const applyTo = target === "both" ? "" : ` to ${MODE_WORD[target]}`;
  const previewOf = (entry: ThemeEntry) => entry.theme[target === "both" && entry.file ? entry.file.appearance : mode];
  const apply = async (entry: ThemeEntry, as: PickTarget = target, row = entry.key) => {
    if (busy) return;
    setBusy(true);
    try {
      say(await library.apply(entry, as, painter, dark, currentKey(active, targetMode(as, dark) === "dark")), row);
    } finally {
      setBusy(false);
    }
  };

  const undo = async (action: Undo) => {
    if (busy) return;
    setBusy(true);
    try {
      say(await library.undo(action, painter, dark), notice?.row);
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
      root.current?.querySelector<HTMLElement>(".tl-saved [role=heading]")?.focus();
    } catch (e) {
      say({
        text: `Could not delete ${entry.name}: ${errorText(e)}`,
        undo: null,
        fail: true,
      });
    } finally {
      setBusy(false);
    }
  };

  const edit = (entry: ThemeEntry) => {
    touched.current = false;
    back.current = entry.key;
    clearNotice();
    setEditing({
      target: editTarget(entry, mode),
      mode,
      pick: target,
      from: entry.id,
    });
  };

  const exportEntry = (entry: ThemeEntry) => {
    if (entry.id && entry.file) downloadFile(`${entry.id}.json`, exportText(entry.file));
  };

  const editorSaved = async (saved: ThemeSaved, session: Editing) => {
    library.touch();
    if (editingNow.current !== session) return void library.repaint();
    setBusy(true);
    const done = library.saved(saved, session.target, session.pick, painter, dark);
    const row = back.current;
    setEditing(null);
    try {
      say(await done, row ?? undefined);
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
    if (mine) root.current?.querySelector<HTMLElement>(".tl-saved [role=heading]")?.focus();
  };

  const toggle = (key: string) => {
    setOpened((was) => {
      const next = new Set(was);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  };

  const locate = (entry: ThemeEntry) => {
    if (entry.pack && !opened.has(entry.pack.key)) {
      back.current = entry.key;
      toggle(entry.pack.key);
    } else {
      showTheme(root.current, entry.key, true);
    }
  };

  const fetchPack = async (group: PackGroup) => {
    const ext = splitExtension(group.extension);
    if (!openVsx || !ext) return;
    fetches.current.get(group.key)?.abort();
    const ctl = new AbortController();
    fetches.current.set(group.key, ctl);
    setFetched((f) => ({ ...f, [group.key]: { state: "loading" } }));
    let got: Fetched;
    try {
      const installed = await openVsx.install({ ...ext, version: group.version }, { signal: ctl.signal });
      got = installed.version === group.version ? { state: "ready", installed } : { state: "failed", error: `Open VSX sent version ${installed.version}, not ${group.version}.` };
    } catch (e) {
      got = { state: "failed", error: openVsxError(e, "install") };
    } finally {
      if (fetches.current.get(group.key) === ctl) fetches.current.delete(group.key);
    }
    if (alive.current && !ctl.signal.aborted) setFetched((f) => ({ ...f, [group.key]: got }));
  };

  const addPalette = async (palette: Palette) => {
    if (busy) return;
    const now = library.snapshot().themes;
    if (now === null || savedPalette(now, palette.source)) return;
    const first = prepare(palette.source, now);
    const next = first.ok && first.candidate.clash ? keepBoth(first.candidate, now) : first;
    if (!next.ok) {
      say({
        text: `Could not save ${palette.label}: ${next.problems.map(problemLine).join("; ")}`,
        undo: null,
        fail: true,
      });
      return;
    }
    const { id, file } = next.candidate;
    setBusy(true);
    try {
      const saved = await library.track(() => library.writer.save(id, file, { create: true }));
      library.keep(saved.theme);
      const paintError = await library.paint(saved, painter);
      if (paintError)
        say({
          text: `Saved ${saved.theme.name} to your themes, but ${paintError}. Reload the page to see the board's theme.`,
          undo: null,
          fail: true,
        });
      else
        say({
          text: `Saved ${saved.theme.name} to your themes.`,
          undo: null,
          fail: false,
        });
    } catch (e) {
      if (conflict(e)) {
        const fresh = await library.load();
        const reload = fresh ? "Your themes are reloaded: try again." : "Your themes could not be reloaded; retry them before saving.";
        say({
          text: `${file.name} was not saved, because ${errorText(e)}. ${reload}`,
          undo: null,
          fail: true,
        });
      } else
        say({
          text: `Could not save ${file.name}: ${errorText(e)}`,
          undo: null,
          fail: true,
        });
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const unsaved = (group: PackGroup) => {
    const state = fetched[group.key];
    const ext = splitExtension(group.extension);
    if (!openVsx || !ext) return null;
    const what = packName(group);
    if (!state || state.state === "failed") {
      return (
        <div className="tl-find">
          {state ? (
            <p className="ti-status is-fail" role="alert">
              {state.error}
            </p>
          ) : null}
          <button type="button" className="pbtn quiet" aria-label={`Find the other palettes of ${what}`} onClick={() => void fetchPack(group)}>
            {state ? "Try again" : "Find the other palettes"}
          </button>
        </div>
      );
    }
    if (state.state === "loading") return <p className="meta tl-find">Getting {what} from Open VSX…</p>;
    const themes = stored ?? [];
    const palettes = pending.get(group.key) ?? [];
    if (palettes.length === 0) return <p className="meta tl-find">Every palette of {what} is in your themes.</p>;
    return (
      <ul className="tl-list" aria-label={`Palettes of ${what} not saved yet`}>
        {palettes.map((p) => {
          const ok = p.prepared.ok ? p.prepared.candidate : null;
          const note = !p.prepared.ok ? `Refused: ${p.prepared.problems.map(problemLine).join("; ")}` : ok?.clash ? `Name in use, saved as ${nextName(ok.file.name, themes)}` : "Not saved yet";
          return (
            <li key={p.label} className="tl-row" data-palette={p.label}>
              {ok ? <Wireframe palette={ok.theme[mode]} /> : <span />}
              <span className="tl-text">
                <span className="tl-name">{p.label}</span>
                <span className="tl-tags">
                  <span className="tl-tag">{note}</span>
                </span>
              </span>
              <span className="tl-acts">
                <button type="button" className="pbtn" aria-label={`Save ${p.label}`} disabled={busy || !ok} onClick={() => void addPalette(p)}>
                  Save
                </button>
              </span>
            </li>
          );
        })}
      </ul>
    );
  };

  const packRow = (group: PackGroup) => {
    const as = switchTarget(active, group, target);
    const asMode = targetMode(as, dark);
    const pressed = heldVariant(active, group, asMode);
    const shownOne = shownVariant(active, group, mode);
    const held = packModes(active, group).length > 0;
    const expanded = opened.has(group.key);
    const subId = `${uid}-${[...group.key].map((c) => c.codePointAt(0)!.toString(16)).join("-")}`;
    const short = shortNames(group.variants.map((v) => v.name));
    return (
      <li key={group.key} className="tl-row tl-pack" data-pack-key={group.key} data-current={held ? "" : undefined}>
        <Wireframe palette={previewOf(shownOne)} />
        <span className="tl-text">
          <span className="tl-name">
            {group.label}
            <span className="tp-detail">
              {group.version}, {paletteWord(group.variants.length)}
            </span>
          </span>
          <span className="tl-tags">
            {held ? (
              <span className="tl-tag is-current">
                <Icon name="clear" small />
                {packCurrentWord(active, group)}
              </span>
            ) : null}
          </span>
        </span>
        <span className="tl-acts">
          <button type="button" className="pbtn quiet" aria-expanded={expanded} aria-controls={subId} aria-label={`Manage the palettes of ${packName(group)}`} onClick={() => toggle(group.key)}>
            {expanded ? "Done" : "Manage"}
          </button>
        </span>
        <span className="tl-variants" role="group" aria-label={`Switch ${packName(group)} palette${as === "both" ? "" : ` for ${as} mode`}`}>
          <span className="meta">{as === "both" ? "Both modes" : `${MODE_WORD[as]} mode only`}</span>
          {group.variants.map((v, i) => (
            <button
              key={v.key}
              type="button"
              className="tl-variant"
              aria-label={v.name}
              aria-pressed={v.key === pressed?.key}
              aria-disabled={busy || undefined}
              onClick={() => (busy || isApplied(active, v.key, as) ? undefined : void apply(v, as, group.key))}
            >
              {short[i]}
            </button>
          ))}
        </span>
        {feedback(group.key)}
        {expanded ? (
          <div id={subId} className="tl-sub">
            <ul className="tl-list" aria-label={`Saved palettes of ${packName(group)}`}>
              {group.variants.map((item) => row(item))}
            </ul>
            {unsaved(group)}
          </div>
        ) : null}
      </li>
    );
  };

  const row = (entry: ThemeEntry, group?: string) => {
    const own = entry.group === "library";
    return (
      <ThemeRow key={entry.key} entry={entry} active={active} target={target} group={group} feedback={feedback(entry.key)}>
        <span className="tl-acts">
          <button type="button" className="pbtn" aria-label={applyTo ? `Apply${applyTo}, ${entry.name}` : `Apply ${entry.name}`} disabled={busy || isApplied(active, entry.key, target)} onClick={() => void apply(entry)}>
            Apply{applyTo}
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
      </ThemeRow>
    );
  };

  const mine = entries.filter((e) => e.group === "library");
  const listed = groupPacks(mine);
  const builtins = entries.filter((e) => e.group !== "library");
  const feedbackRow = detached ? undefined : noticeRow;
  const feedback = (row?: string) => notice && feedbackRow === row && <ThemeNotice notice={notice} busy={busy} onUndo={undo} />;
  const mineHead = `${uid}-mine`;
  const baseEntry = entries.find((e) => e.key === currentKey(active, mode === "dark")) ?? entries[0]!;
  const listBase = (): ChatBase | null => (stored === null ? null : { basedOn: baseEntry.id, file: baseEntry.file ?? seedFile(baseEntry.baseName, baseEntry.theme, mode) });
  const chat = (base: () => ChatBase | null, baseName: string, paint: boolean) =>
    sessions ? (
      <ThemeChat
        client={sessions}
        library={library}
        sessions={liveSessions}
        sessionId={chatSession}
        onSession={setChatSession}
        base={base}
        baseName={baseName}
        painter={chatPainter}
        dark={dark}
        target={target}
        shown={shown && (!paint || showChat)}
        paint={paint}
      />
    ) : null;
  const builtinHead = `${uid}-builtin`;
  const saved = loadError ? "Could not load · Retry" : stored === null ? "Loading…" : savedLabel(mine);
  const scope = target === "both" ? "both modes" : `${target} mode`;
  const chatLabel = chatSession ? "Continue your session" : `Ask an agent to adjust ${baseEntry.name}`;

  return (
    <div className="tl" ref={root}>
      {editing ? (
        <ThemeEditor
          target={editing.target}
          saveEffect={saveEffect(editing, active)}
          onTouch={() => { touched.current = true; }}
          navigation={destination && (
            <span className="te-sub" ref={prompt} tabIndex={-1}>
              <span>Save or cancel this edit to open {destination.label}.</span>{" "}
              <button type="button" className="linkish" onClick={() => {
                setDestination(null);
                root.current?.querySelector<HTMLInputElement>(".te-name input")?.focus();
              }}>Stay here</button>
            </span>
          )}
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
          describe={sessions ? (file) => chat(() => ({ basedOn: editing.from, file }), "the theme you are editing", false) : undefined}
        />
      ) : null}
      <div className="tl-lib" hidden={editing !== null}>
        <div className="tl-top">
          <div className="tl-assignment">
            <h4>Current themes</h4>
            <dl className="tl-current">
              {MODES.map((m) => {
                const entry = entries.find((e) => e.key === currentKey(active, m === "dark"));
                return (
                  <div className="tl-mode" key={m}>
                    <dt>{MODE_WORD[m]}</dt>
                    <dd>
                      {entry ? (
                        <>
                          <BoardPreview palette={entry.theme[m]} />
                          <button type="button" className="linkish tl-locate" aria-label={`Show ${entry.name} in the library, current for ${m} mode`} onClick={() => locate(entry)}>
                            <span>{entry.name}</span>
                            <Icon name="chevron" small />
                          </button>
                        </>
                      ) : <strong>{stored || loadError ? "Unavailable" : "Loading…"}</strong>}
                    </dd>
                  </div>
                );
              })}
            </dl>
            {(active.light === null || active.dark === null) && (
              <p className="meta">Default follows each person’s layout. Yours is {SKIN_WORD[skin]}.</p>
            )}
          </div>
          <div className="tl-apply">
            <div>
              <span className="tl-label" aria-hidden="true">Apply to</span>
              <p className="meta" id={uid + "-scope"}>
                Applying a theme changes {scope} for everyone.{listed.some(isPack) && " Pack shortcuts show which modes they change."}
              </p>
            </div>
            <Segmented legend="Apply to" describedBy={uid + "-scope"} options={TARGET_OPTIONS} value={target} onChange={setTarget} />
          </div>
        </div>
        {detached && feedbackHost ? shown && !editing && createPortal(feedback(), feedbackHost) : feedback()}
        <div className="tl-tasks">
          <details className="tl-saved conf-inset conf-fold">
            <SectionSummary id={mineHead} title="Your themes">{saved}</SectionSummary>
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
                {listed.map((item) => (isPack(item) ? packRow(item) : row(item, listed.length > 1 ? mineHead : undefined)))}
              </ul>
            ) : null}
          </details>
          <details className="tl-presets conf-inset conf-fold">
            <SectionSummary id={builtinHead} title="Built-in themes">
              <span className="tl-count">{builtins.length} to use or customize</span>
              <span className="tl-guide">Open a theme to apply it, customize a copy or export a file.</span>
            </SectionSummary>
            <ul className="tl-list" aria-labelledby={builtinHead}>
              {builtins.map((item) => row(item, builtinHead))}
            </ul>
          </details>
          {children && (
            <div className="tl-import conf-inset conf-fold">
              <details name={uid} onToggle={(e) => setShowImport(e.currentTarget.open)}>
                <SectionSummary id={uid + "-import"} title="Import a theme">Open VSX, a file or pasted text</SectionSummary>
                {children(editing !== null || !showImport, target)}
              </details>
              <SectionLinks label="Import source" links={[["Open VSX", ".ti-search"], ["From a file", ".ti-file-head"], ["Paste", ".ti-paste"]]} />
            </div>
          )}
          {sessions && (
            <details className="tl-chat conf-inset conf-fold" name={uid} onToggle={(e) => setShowChat(e.currentTarget.open)}>
              <SectionSummary id={uid + "-chat"} title="Theme chat">{showChat && !chatSession ? "Preview a draft here" : chatLabel}</SectionSummary>
              {!editing && chat(listBase, baseEntry.name, true)}
            </details>
          )}
        </div>
      </div>
    </div>
  );
}
