import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type DragEvent } from "react";
import type { OpenVsxResult } from "../api/generated/OpenVsxResult";
import type { OpenVsxSearch } from "../api/generated/OpenVsxSearch";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { StoredTheme } from "../api/generated/StoredTheme";
import { isApiError } from "../api/errors";
import type { OpenVsxClient, ThemeChoice, ThemeClient, ThemeGuard } from "../api/themes";
import { FORMAT_WORD, keepBoth, openVsxError, preparePalettes, prepare, problemLine, replaceInto, tooBig, type Candidate, type ImportSource, type Palette } from "./import/flow";
import type { ImportFormat } from "./import";
import { errorText, restorable, ThemeLibrary } from "./library";
import { createPainter, type ThemePainter } from "./paint";
import { undoChoice } from "./picker";
import { useOptionalPrefs } from "./PrefsContext";
import { resolveDark } from "./prefs";
import type { ResolvedTheme } from "./resolve";
import type { Problem } from "./schema";
import { useSystemDark } from "./ThemePicker";
import { Wireframe } from "./Wireframe";
import "./picker.css";
import "./import.css";

export const SEARCH_DEBOUNCE_MS = 350;
const PASTED = "the pasted text";

type Result =
  | { kind: "candidate"; source: ImportSource; name: string | null; back?: Result }
  | { kind: "refused"; from: string; format: ImportFormat | null; problems: Problem[] }
  | { kind: "palettes"; title: string; palettes: Palette[] };

type Restore = Pick<StoredTheme, "id" | "name" | "file" | "version">;

interface Undo {
  choice: ThemeChoice | null;
  restore: Restore | null;
}

interface Status {
  seq: number;
  text: string;
  undo: Undo | null;
  fail: boolean;
}

type Found = OpenVsxSearch & { more: boolean; asked: string };

const conflict = (e: unknown) => isApiError(e) && e.status === 412;

export interface ThemeImportProps {
  themes: ThemeClient;
  openVsx: OpenVsxClient;
  active: boolean;
  focusSeq?: number;
  painter?: ThemePainter;
  library?: ThemeLibrary;
}

function Problems({ problems }: { problems: readonly string[] }) {
  return (
    <ul className="ti-problems">
      {problems.map((p, i) => (
        <li key={`${i}:${p}`}>{p}</li>
      ))}
    </ul>
  );
}

function Wires({ theme }: { theme: ResolvedTheme }) {
  return (
    <div className="ti-wires">
      <span className="ti-wire">
        <Wireframe palette={theme.light} />
        <span>Light</span>
      </span>
      <span className="ti-wire">
        <Wireframe palette={theme.dark} />
        <span>Dark</span>
      </span>
    </div>
  );
}

export function ThemeImport({ themes, openVsx, active, focusSeq = 0, painter: given, library: shared }: ThemeImportProps) {
  const [painter] = useState(() => given ?? createPainter());
  const [own] = useState(() => (shared ? null : new ThemeLibrary(themes)));
  const store = shared ?? own!;
  const { themes: library, loadError } = useSyncExternalStore(store.subscribe, store.snapshot);
  const prefs = useOptionalPrefs()?.prefs;
  const systemDark = useSystemDark();
  const dark = prefs ? resolveDark(prefs.theme, systemDark) : systemDark;
  const [result, setResult] = useState<Result | null>(null);
  const [hover, setHover] = useState<ResolvedTheme | null>(null);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [paste, setPaste] = useState("");
  const [dragging, setDragging] = useState(false);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<Found | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState("");
  const [installing, setInstalling] = useState<string | null>(null);
  const [asking, setAsking] = useState<string | null>(null);
  const keepRef = useRef<HTMLButtonElement>(null);
  const replaceRef = useRef<HTMLButtonElement>(null);
  const askBack = useRef(false);
  const search = useRef<HTMLInputElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const resultHead = useRef<HTMLHeadingElement>(null);
  const statusSeq = useRef(0);
  const moveFocus = useRef(false);
  const alive = useRef(true);
  const installCtl = useRef<AbortController | null>(null);
  const sourceSeq = useRef(0);
  const uid = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      installCtl.current?.abort();
    };
  }, []);

  const say = useCallback((text: string, undo: Undo | null = null, fail = false) => {
    statusSeq.current += 1;
    setStatus({ seq: statusSeq.current, text, undo, fail });
  }, []);

  const load = useCallback(() => store.load(), [store]);

  useEffect(() => {
    if (active) store.ensure();
  }, [active, library, loadError, store]);

  const focused = useRef(0);
  useEffect(() => {
    if (!active || focusSeq === focused.current) return;
    focused.current = focusSeq;
    search.current?.focus();
  }, [active, focusSeq]);

  const prepared = useMemo(() => {
    if (result?.kind !== "candidate") return null;
    const source = result.name === null ? result.source : { ...result.source, name: result.name };
    return prepare(source, library ?? []);
  }, [result, library]);

  const candidate = prepared?.ok ? prepared.candidate : null;
  const rows = useMemo(
    () => (result?.kind === "palettes" ? result.palettes.map((p) => ({ ...p, prepared: prepare(p.source, library ?? []) })) : []),
    [result, library],
  );
  const shown = hover ?? candidate?.theme ?? null;

  useLayoutEffect(() => {
    if (active && shown && !busy) painter.preview(shown, dark);
    else painter.restore();
  }, [active, shown, busy, dark, painter]);

  useEffect(() => () => painter.restore(), [painter]);

  useEffect(() => {
    if (!moveFocus.current || !result) return;
    moveFocus.current = false;
    resultHead.current?.focus();
    resultHead.current?.scrollIntoView?.({ block: "nearest" });
  }, [result]);

  const show = useCallback((next: Result | null, focus = true) => {
    moveFocus.current = focus && next !== null;
    setHover(null);
    setResult(next);
  }, []);

  const offer = useCallback(
    (source: ImportSource, focus = true, back?: Result) => {
      setStatus(null);
      show({ kind: "candidate", source, name: null, back }, focus);
    },
    [show],
  );

  const repaint = useCallback(
    (saved: ThemeSaved) => {
      void store.paint(saved, painter);
    },
    [store, painter],
  );

  const apply = useCallback(
    async (saved: ThemeSaved, theme: ResolvedTheme, restore: Restore | null) => {
      const { id, name } = saved.theme;
      painter.hold(theme, dark);
      let settled;
      try {
        settled = await store.pick({ theme: id }, painter);
      } catch (e) {
        painter.release();
        repaint(saved);
        say(`${name} is in your library, but the board could not apply it: ${errorText(e)}`, restore ? { choice: null, restore } : null, true);
        return;
      }
      const undo = { choice: undoChoice(settled.saved.previous, "both"), restore };
      if (settled.paintError) say(`Theme ${name} is saved, but ${settled.paintError}. Reload the page to see it.`, undo, true);
      else say(`Theme: ${name}.`, undo);
    },
    [store, painter, dark, say, repaint],
  );

  const saveAndApply = useCallback(
    async (chosen: Candidate, replacing: StoredTheme | null) => {
      if (!alive.current) return;
      setBusy(true);
      try {
        const guard: ThemeGuard = replacing ? { version: replacing.version } : { create: true };
        let saved;
        try {
          saved = await store.track(() => themes.save(chosen.id, chosen.file, guard));
        } catch (e) {
          if (!alive.current) return;
          if (conflict(e)) {
            const fresh = await load();
            const next = fresh ? "Your library is reloaded: check the preview and save again." : "Your library could not be reloaded; retry it before saving.";
            say(`${chosen.file.name} was not saved, because ${errorText(e)}. ${next}`, null, true);
          } else say(`Could not save ${chosen.file.name}: ${errorText(e)}`, null, true);
          return;
        }
        store.keep(saved.theme);
        if (!alive.current) {
          repaint(saved);
          return;
        }
        setPaste("");
        show(null);
        const restore = replacing && restorable(replacing.id, replacing.file) ? { id: replacing.id, name: replacing.name, file: replacing.file, version: saved.theme.version } : null;
        await apply(saved, chosen.theme, restore);
      } finally {
        if (alive.current) setBusy(false);
      }
    },
    [themes, store, apply, load, say, show, repaint],
  );

  const commit = (how: "save" | "replace" | "keep", sure = false) => {
    if (!candidate || busy || library === null) return;
    if (how === "replace" && candidate.clash && !sure && !restorable(candidate.clash.id, candidate.clash.file)) {
      setAsking(candidate.clash.id);
      return;
    }
    setAsking(null);
    const next = how === "replace" ? replaceInto(candidate) : how === "keep" ? keepBoth(candidate, library) : { ok: true as const, candidate };
    if (!next.ok) {
      say(`Could not save ${candidate.file.name}: ${next.problems.map(problemLine).join("; ")}`, null, true);
      return;
    }
    void saveAndApply(next.candidate, how === "replace" ? candidate.clash : null);
  };

  const undo = async (u: Undo) => {
    if (busy) return;
    setBusy(true);
    let left = u;
    let restored: ThemeSaved | null = null;
    try {
      if (u.restore) {
        restored = await store.restore(u.restore.id, u.restore.file, { version: u.restore.version });
        if (!alive.current) {
          repaint(restored);
          return;
        }
        left = { choice: u.choice, restore: null };
      }
      if (!u.choice) {
        say(`Restored ${u.restore?.name ?? "the theme"}.`);
        return;
      }
      painter.hold(null, dark);
      let settled;
      try {
        settled = await store.pick(u.choice, painter);
      } catch (e) {
        painter.release();
        if (restored) repaint(restored);
        throw e;
      }
      const done = u.restore ? `Restored ${u.restore.name} and the previous theme.` : "Restored the previous theme.";
      if (settled.paintError) say(`${done} ${settled.paintError}. Reload the page to see it.`, null, true);
      else say(done);
    } catch (e) {
      if (conflict(e) && left.restore) say(`Could not undo: ${left.restore.name} changed after the import replaced it, so the board keeps it as it is.`, null, true);
      else say(`Could not restore the previous theme: ${errorText(e)}`, left.choice || left.restore ? left : null, true);
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const readFile = async (file: File | undefined) => {
    if (!file) return;
    const seq = ++sourceSeq.current;
    const big = tooBig(file.size);
    if (big) {
      setStatus(null);
      show({ kind: "refused", from: file.name, format: null, problems: [big] });
      return;
    }
    let text: string;
    try {
      text = await file.text();
    } catch (e) {
      if (seq === sourceSeq.current && alive.current) say(`Could not read ${file.name}: ${errorText(e)}`, null, true);
      return;
    }
    if (seq === sourceSeq.current && alive.current) offer({ text, from: file.name });
  };

  useEffect(() => {
    if (prepared && !prepared.ok && result?.kind === "candidate" && result.name === null) {
      show({ kind: "refused", from: result.source.from, format: prepared.format, problems: prepared.problems }, false);
    }
  }, [prepared, result, show]);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setFound(null);
      setSearchError("");
      setSearching(false);
      return;
    }
    const ctl = new AbortController();
    const timer = window.setTimeout(() => {
      setSearching(true);
      openVsx.search(q, { signal: ctl.signal }).then(
        (got) => {
          if (ctl.signal.aborted) return;
          setFound({ ...got, more: false, asked: q });
          setSearchError("");
          setSearching(false);
        },
        (e: unknown) => {
          if (ctl.signal.aborted) return;
          setFound(null);
          setSearchError(openVsxError(e, "search"));
          setSearching(false);
        },
      );
    }, SEARCH_DEBOUNCE_MS);
    return () => {
      window.clearTimeout(timer);
      ctl.abort();
    };
  }, [query, openVsx]);

  const current = found && found.asked === query.trim() ? found : null;

  const more = () => {
    if (!current || current.nextOffset === null || current.more) return;
    const was = current;
    setFound({ ...was, more: true });
    openVsx.search(was.asked, { offset: was.nextOffset! }).then(
      (got) => setFound((now) => (now?.asked === was.asked && now.nextOffset === was.nextOffset && now.more ? { ...got, results: [...now.results, ...got.results], more: false, asked: was.asked } : now)),
      (e: unknown) => {
        let same = false;
        setFound((now) => {
          same = now?.asked === was.asked && now.nextOffset === was.nextOffset && now.more;
          return same && now ? { ...now, more: false } : now;
        });
        if (same) setSearchError(openVsxError(e, "search"));
      },
    );
  };

  const install = async (ext: OpenVsxResult) => {
    if (busy || installing || library === null) return;
    const key = `${ext.namespace}.${ext.name}`;
    const seq = ++sourceSeq.current;
    const ctl = new AbortController();
    installCtl.current = ctl;
    setInstalling(key);
    setStatus(null);
    let installed;
    try {
      installed = await openVsx.install({ namespace: ext.namespace, name: ext.name, version: ext.version }, { signal: ctl.signal });
    } catch (e) {
      if (ctl.signal.aborted || !alive.current) return;
      setInstalling(null);
      say(openVsxError(e, "install"), null, true);
      return;
    } finally {
      if (installCtl.current === ctl) installCtl.current = null;
    }
    if (!alive.current) return;
    setInstalling(null);
    if (seq !== sourceSeq.current) return;
    const palettes = preparePalettes(installed, library);
    const only = palettes.length === 1 ? palettes[0]! : null;
    if (only) {
      if (only.prepared.ok) offer(only.source);
      else show({ kind: "refused", from: only.source.from, format: "vscode", problems: only.prepared.problems });
      return;
    }
    show({ kind: "palettes", title: installed.displayName, palettes });
  };

  const onDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragging(false);
    void readFile(e.dataTransfer.files[0]);
  };

  const clashing = candidate?.clash ?? null;
  const confirming = clashing !== null && asking === clashing.id && !restorable(clashing.id, clashing.file);
  const ready = library !== null && !busy && !loadError;
  useLayoutEffect(() => {
    if (confirming) keepRef.current?.focus();
    else if (askBack.current) {
      askBack.current = false;
      replaceRef.current?.focus();
    }
  }, [confirming]);
  const headId = `${uid}-result`;

  const resultView = () => {
    if (!result) return null;
    if (result.kind === "refused") {
      return (
        <section className="ti-result is-fail" aria-labelledby={headId}>
          <h4 id={headId} ref={resultHead} tabIndex={-1}>
            {result.format ? `Could not import ${result.from} as a ${FORMAT_WORD[result.format]}` : `Could not import ${result.from}`}
          </h4>
          <Problems problems={result.problems.map(problemLine)} />
          <div className="ti-acts">
            <button type="button" className="pbtn quiet" onClick={() => show(null)}>
              Dismiss
            </button>
          </div>
        </section>
      );
    }
    if (result.kind === "palettes") {
      return (
        <section className="ti-result" aria-labelledby={headId}>
          <h4 id={headId} ref={resultHead} tabIndex={-1}>
            Palettes in {result.title}
          </h4>
          <p className="meta">Point at a palette to preview it on the board. Pick one to open it.</p>
          <ul className="ti-palettes">
            {rows.map((row, i) => {
              const theme = row.prepared.ok ? row.prepared.candidate.theme : null;
              const problems = row.prepared.ok ? [] : row.prepared.problems.map(problemLine);
              return (
                <li key={i}>
                  <button
                    type="button"
                    className="ti-palette"
                    disabled={!ready || !theme}
                    onPointerEnter={() => theme && setHover(theme)}
                    onPointerLeave={() => setHover(null)}
                    onFocus={() => theme && setHover(theme)}
                    onBlur={() => setHover(null)}
                    onClick={() => offer(row.source, true, result)}
                  >
                    {theme ? <Wireframe palette={theme[dark ? "dark" : "light"]} /> : <span className="tp-wire ti-wire-none" aria-hidden="true" />}
                    <span className="ti-palette-name">
                      {row.label}
                      <span className="tp-detail">{!theme ? "Refused" : row.prepared.ok && row.prepared.candidate.clash ? "Already in your library" : ""}</span>
                    </span>
                  </button>
                  {problems.length ? <Problems problems={problems} /> : null}
                </li>
              );
            })}
          </ul>
          <div className="ti-acts">
            <button type="button" className="pbtn quiet" onClick={() => show(null)}>
              Done
            </button>
          </div>
        </section>
      );
    }
    const name = result.name ?? candidate?.file.name ?? "";
    return (
      <section className="ti-result" aria-labelledby={headId}>
        <h4 id={headId} ref={resultHead} tabIndex={-1}>
          Preview
        </h4>
        <p className="meta">
          {candidate ? `A ${FORMAT_WORD[candidate.format]} from ${result.source.from}. ` : `From ${result.source.from}. `}
          The board shows it now. Nothing is saved until you save it.
        </p>
        {candidate ? <Wires theme={candidate.theme} /> : null}
        <div className="ti-field">
          <label htmlFor={`${uid}-name`}>Name</label>
          <input
            id={`${uid}-name`}
            className="ti-input"
            type="text"
            maxLength={48}
            spellCheck={false}
            autoComplete="off"
            value={name}
            onChange={(e) => setResult({ ...result, name: e.target.value })}
          />
        </div>
        {prepared && !prepared.ok ? <Problems problems={prepared.problems.map(problemLine)} /> : null}
        {clashing ? (
          <p className="ti-clash">
            A theme named “{clashing.name}” is already in your library. Replace it, or keep both and save this one as a new theme.
          </p>
        ) : null}
        {candidate?.notes.length ? (
          <details className="ti-notes">
            <summary>{candidate.notes.length === 1 ? "1 change to fit the board" : `${candidate.notes.length} changes to fit the board`}</summary>
            <Problems problems={candidate.notes} />
          </details>
        ) : null}
        {loadError ? (
          <p className="ti-status is-fail">
            Could not load your themes: {loadError}{" "}
            <button type="button" className="pbtn quiet" onClick={() => void load()}>
              Retry
            </button>
          </p>
        ) : library === null ? (
          <p className="meta">Loading your themes…</p>
        ) : null}
        {confirming ? (
          <div className="ti-confirm" role="group" aria-label={`Replace ${clashing.name} for good?`}>
            <p className="ti-warn" role="alert">
              The saved {clashing.name} no longer passes the board's checks, so Undo cannot bring it back after you replace it. Export it from Settings &gt; Themes first to keep a copy.
            </p>
            <div className="ti-acts">
              <button
                type="button"
                ref={keepRef}
                className="pbtn"
                onClick={() => {
                  askBack.current = true;
                  setAsking(null);
                }}
              >
                Keep it
              </button>
              <button type="button" className="pbtn conf-go" disabled={!ready || !candidate} onClick={() => commit("replace", true)}>
                Replace for good
              </button>
            </div>
          </div>
        ) : null}
        <div className="ti-acts">
          {confirming ? null : clashing ? (
            <>
              <button type="button" ref={replaceRef} className="pbtn conf-go" disabled={!ready || !candidate} onClick={() => commit("replace")}>
                Replace and apply
              </button>
              <button type="button" className="pbtn" disabled={!ready || !candidate} onClick={() => commit("keep")}>
                Keep both and apply
              </button>
            </>
          ) : (
            <button type="button" className="pbtn conf-go" disabled={!ready || !candidate} onClick={() => commit("save")}>
              Save and apply
            </button>
          )}
          <button
            type="button"
            className="pbtn quiet"
            disabled={busy}
            onClick={() => {
              if (result.source.from === PASTED) setPaste("");
              show(result.back ?? null);
            }}
          >
            {result.back ? "Back" : "Cancel"}
          </button>
        </div>
      </section>
    );
  };

  return (
    <div className="ti" id="theme-import">
      <p className="meta">
        Add a theme to the board's library from Open VSX, or from a VS Code theme, a base16 or base24 scheme, a T3 Code theme or a board theme file. Themes
        are saved on the board for every browser.
      </p>
      {status ? (
        <div className={`ti-status${status.fail ? " is-fail" : ""}`} role={status.fail ? "alert" : "status"}>
          <span key={status.seq}>{status.text}</span>
          {status.undo ? (
            <button type="button" className="pbtn" disabled={busy} onClick={() => status.undo && void undo(status.undo)}>
              Undo
            </button>
          ) : null}
        </div>
      ) : null}
      {loadError && result?.kind !== "candidate" ? (
        <p className="ti-status is-fail">
          Could not load your themes: {loadError}{" "}
          <button type="button" className="pbtn quiet" onClick={() => void load()}>
            Retry
          </button>
        </p>
      ) : null}
      {resultView()}
      <section className="ti-source" aria-labelledby={`${uid}-ovsx`}>
        <h4 id={`${uid}-ovsx`}>Open VSX</h4>
        <input
          ref={search}
          className="tp-search ti-search"
          type="search"
          aria-label="Search Open VSX themes"
          placeholder="Search Open VSX themes"
          autoComplete="off"
          spellCheck={false}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <p className="meta" role="status">
          {searching ? "Searching…" : current && current.results.length === 0 ? `No theme extension matches “${current.asked}”.` : ""}
        </p>
        {searchError ? <p className="ti-status is-fail">{searchError}</p> : null}
        {current && current.results.length > 0 ? (
          <ul className="ti-found" aria-label="Open VSX themes">
            {current.results.map((ext) => {
              const key = `${ext.namespace}.${ext.name}`;
              return (
                <li key={key} className="ti-ext">
                  {ext.icon ? <img className="ti-icon" src={ext.icon} alt="" width={32} height={32} /> : <span className="ti-icon" aria-hidden="true" />}
                  <span className="ti-ext-text">
                    <span className="ti-ext-name">{ext.displayName}</span>
                    <span className="tp-detail">
                      {key} · {ext.license} · {ext.themes === 1 ? "1 palette" : `${ext.themes} palettes`}
                    </span>
                    {ext.description ? <span className="ti-ext-desc">{ext.description}</span> : null}
                  </span>
                  <button
                    type="button"
                    className="pbtn"
                    aria-label={`Install ${ext.displayName}`}
                    disabled={!ready || installing !== null}
                    onClick={() => void install(ext)}
                  >
                    {installing === key ? "Installing…" : "Install"}
                  </button>
                </li>
              );
            })}
          </ul>
        ) : null}
        {current?.nextOffset != null ? (
          <button type="button" className="pbtn quiet" disabled={current.more} onClick={more}>
            {current.more ? "Loading…" : "More results"}
          </button>
        ) : null}
      </section>
      <section className="ti-source" aria-labelledby={`${uid}-file`}>
        <h4 id={`${uid}-file`}>From a file</h4>
        <div
          className={`ti-drop${dragging ? " is-over" : ""}`}
          onDragOver={(e) => {
            e.preventDefault();
            setDragging(true);
          }}
          onDragLeave={() => setDragging(false)}
          onDrop={onDrop}
          data-testid="theme-drop"
        >
          <span>Drop a theme file here, or</span>
          <button type="button" className="pbtn" onClick={() => fileInput.current?.click()}>
            Choose a file…
          </button>
          <input
            ref={fileInput}
            type="file"
            hidden
            aria-label="Theme file"
            accept=".json,.jsonc,.yaml,.yml,.txt,application/json,text/yaml"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              void readFile(file);
            }}
          />
        </div>
        <label className="ti-field" htmlFor={`${uid}-paste`}>
          Or paste a theme
        </label>
        <textarea
          id={`${uid}-paste`}
          className="ti-paste mono"
          rows={4}
          spellCheck={false}
          placeholder="Paste VS Code theme JSON, a base16 scheme, a T3 Code theme or a board theme"
          value={paste}
          onChange={(e) => {
            const text = e.target.value;
            sourceSeq.current += 1;
            setPaste(text);
            if (text.trim()) offer({ text, from: PASTED }, false);
            else if (result?.kind !== "palettes") show(null);
          }}
        />
      </section>
    </div>
  );
}
