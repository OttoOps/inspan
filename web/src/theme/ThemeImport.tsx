import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type DragEvent } from "react";
import type { OpenVsxResult } from "../api/generated/OpenVsxResult";
import type { OpenVsxSearch } from "../api/generated/OpenVsxSearch";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { StoredTheme } from "../api/generated/StoredTheme";
import { isApiError } from "../api/errors";
import type { OpenVsxClient, ThemeChoice, ThemeClient, ThemeGuard } from "../api/themes";
import { FORMAT_WORD, keepBoth, openVsxError, preparePalettes, prepare, problemLine, replaceInto, savedPalette, tooBig, type Candidate, type ImportSource, type Palette } from "./import/flow";
import type { ImportFormat } from "./import";
import { errorText, restorable, ThemeLibrary } from "./library";
import { createPainter, type ThemePainter } from "./paint";
import { choiceFor, modeOf, pickWord, targetMode, undoChoice, type PickTarget } from "./picker";
import { useOptionalPrefs } from "./PrefsContext";
import { resolveDark } from "./prefs";
import type { ResolvedTheme } from "./resolve";
import type { Problem } from "./schema";
import { useSystemDark } from "./ThemePicker";
import { nearMatch } from "./near";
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
  restores: Restore[];
}

interface Status {
  seq: number;
  text: string;
  undo: Undo | null;
  fail: boolean;
}

type Found = OpenVsxSearch & { more: boolean; asked: string };

const conflict = (e: unknown) => isApiError(e) && e.status === 412;

function joined(list: readonly string[]): string {
  return list.length < 2 ? (list[0] ?? "") : `${list.slice(0, -1).join(", ")} and ${list.at(-1)}`;
}

const names = (list: readonly string[]) => joined(list.map((n) => `“${n}”`));

function keptAsIs(changed: readonly string[]): string {
  if (changed.length === 0) return "";
  const one = changed.length === 1;
  return `${joined(changed)} changed after the import replaced ${one ? "it" : "them"}, so the board keeps ${one ? "it as it is" : "them as they are"}.`;
}

export interface ThemeImportProps {
  themes: ThemeClient;
  openVsx: OpenVsxClient;
  active: boolean;
  target?: PickTarget;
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

export function ThemeImport({ themes, openVsx, active, target = "both", painter: given, library: shared }: ThemeImportProps) {
  const [painter] = useState(() => given ?? createPainter());
  const [own] = useState(() => (shared ? null : new ThemeLibrary(themes)));
  const store = shared ?? own!;
  useEffect(() => {
    if (!own) return;
    own.open();
    return () => own.close();
  }, [own]);
  const { themes: library, loadError, active: boardActive } = useSyncExternalStore(store.subscribe, store.snapshot);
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
  const [askingAll, setAskingAll] = useState(false);
  const keepRef = useRef<HTMLButtonElement>(null);
  const keepAllRef = useRef<HTMLButtonElement>(null);
  const replaceRef = useRef<HTMLButtonElement>(null);
  const askBack = useRef(false);
  const pointerArmed = useRef(true);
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
    setAskingAll(false);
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
    async (saved: ThemeSaved, theme: ResolvedTheme, restores: Restore[]) => {
      const { id, name } = saved.theme;
      painter.hold(targetMode(target, dark) === modeOf(dark) ? theme : null, dark);
      let settled;
      try {
        settled = await store.pick(choiceFor(id, target), painter, { [id]: saved.theme.version });
      } catch (e) {
        painter.release();
        void store.repaint();
        say(`${name} is in your library, but the board could not apply it: ${errorText(e)}`, restores.length ? { choice: null, restores } : null, true);
        return;
      }
      const undo = { choice: undoChoice(settled.saved.previous, target), restores };
      const word = pickWord(target);
      if (settled.paintError) say(`${word} ${name} is saved, but ${settled.paintError}. Reload the page to see it.`, undo, true);
      else say(`${word}: ${name}.`, undo);
    },
    [store, painter, dark, say, target],
  );

  const saveAndApply = useCallback(
    async (chosen: Candidate, replacing: StoredTheme | null, back: Result | null) => {
      if (!alive.current) return;
      setBusy(true);
      try {
        const guard: ThemeGuard = replacing ? { version: replacing.version } : { create: true };
        let saved;
        try {
          saved = await store.track(() => store.writer.save(chosen.id, chosen.file, guard));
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
        if (back) pointerArmed.current = false;
        show(back);
        const restores = replacing && restorable(replacing.id, replacing.file) ? [{ id: replacing.id, name: replacing.name, file: replacing.file, version: saved.theme.version }] : [];
        await apply(saved, chosen.theme, restores);
      } finally {
        if (alive.current) setBusy(false);
      }
    },
    [store, apply, load, say, show, repaint],
  );

  const saveAll = async (palettes: readonly Palette[], title: string, how: "save" | "replace" | "keep", approved: ReadonlyMap<string, StoredTheme> = new Map()) => {
    if (busy || library === null) return;
    setAskingAll(false);
    setBusy(true);
    const restores: Restore[] = [];
    const mine = new Set<string>();
    let count = 0;
    let last: ThemeSaved | null = null;
    let failure = "";
    try {
      for (const palette of palettes) {
        if (!alive.current) break;
        const now = store.snapshot().themes ?? [];
        if (savedPalette(now, palette.source)) continue;
        const first = prepare(palette.source, now);
        if (!first.ok) continue;
        const clash = first.candidate.clash;
        const replacing = clash && how === "replace" && !mine.has(clash.id) ? (approved.get(clash.id) ?? null) : null;
        const next = !clash ? first : replacing ? replaceInto({ ...first.candidate, clash: replacing }) : keepBoth(first.candidate, now);
        if (!next.ok) {
          failure = `Could not save ${first.candidate.file.name}: ${next.problems.map(problemLine).join("; ")}`;
          break;
        }
        const chosen = next.candidate;
        const guard: ThemeGuard = replacing ? { version: replacing.version } : { create: true };
        let saved: ThemeSaved;
        try {
          saved = await store.track(() => store.writer.save(chosen.id, chosen.file, guard));
        } catch (e) {
          if (conflict(e)) {
            const fresh = await load();
            const reload = fresh ? "Your library is reloaded: check the list and save again." : "Your library could not be reloaded; retry it before saving.";
            failure = `${chosen.file.name} was not saved, because ${errorText(e)}. ${reload}`;
          } else failure = `Could not save ${chosen.file.name}: ${errorText(e)}`;
          break;
        }
        store.keep(saved.theme);
        mine.add(saved.theme.id);
        last = saved;
        count += 1;
        if (replacing && restorable(replacing.id, replacing.file)) restores.push({ id: replacing.id, name: replacing.name, file: replacing.file, version: saved.theme.version });
      }
    } finally {
      if (last) repaint(last);
      if (alive.current) setBusy(false);
    }
    if (!alive.current) return;
    const done = count === 0 ? "" : `Saved ${count === 1 ? "1 palette" : `${count} palettes`} of ${title} to your library.`;
    const undo = restores.length ? { choice: null, restores } : null;
    if (failure) say(done ? `${done} ${failure}` : failure, undo, true);
    else say(done || `Every palette of ${title} is in your library.`, undo);
  };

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
    void saveAndApply(next.candidate, how === "replace" ? candidate.clash : null, result?.kind === "candidate" ? (result.back ?? null) : null);
  };

  const undo = async (u: Undo) => {
    if (busy) return;
    setBusy(true);
    let restored: ThemeSaved | null = null;
    const back: string[] = [];
    const changed: string[] = [];
    try {
      for (const [i, r] of u.restores.entries()) {
        try {
          restored = await store.restore(r.id, r.file, { version: r.version });
          back.push(r.name);
        } catch (e) {
          if (conflict(e)) {
            changed.push(r.name);
            continue;
          }
          if (restored) repaint(restored);
          const kept = keptAsIs(changed);
          if (changed.length) void load();
          if (alive.current) say(`Could not restore ${r.name}: ${errorText(e)}.${kept ? ` ${kept}` : ""}`, { choice: u.choice, restores: u.restores.slice(i) }, true);
          return;
        }
      }
      if (changed.length) void load();
      if (!alive.current) {
        if (restored) repaint(restored);
        return;
      }
      const kept = keptAsIs(changed);
      if (back.length === 0 && kept) {
        say(`Could not undo: ${kept}`, null, true);
        return;
      }
      const also = kept ? ` ${kept}` : "";
      if (!u.choice) {
        const paintError = restored ? await store.paint(restored, painter) : null;
        const done = `Restored ${joined(back) || "the theme"}.${also}`;
        if (paintError) say(`${done} ${paintError}. Reload the page to see it.`, null, true);
        else say(done, null, changed.length > 0);
        return;
      }
      painter.hold(null, dark);
      let settled;
      try {
        settled = await store.pick(u.choice, painter);
      } catch (e) {
        painter.release();
        if (restored) repaint(restored);
        if (alive.current) say(`Could not restore the previous theme: ${errorText(e)}`, { choice: u.choice, restores: [] }, true);
        return;
      }
      const done = `${back.length ? `Restored ${joined(back)} and the previous theme.` : "Restored the previous theme."}${also}`;
      if (settled.paintError) say(`${done} ${settled.paintError}. Reload the page to see it.`, null, true);
      else say(done, null, changed.length > 0);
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

  const asked = query.trim();
  useEffect(() => {
    const q = asked;
    if (!q) {
      setFound(null);
      setSearchError("");
      setSearching(false);
      return;
    }
    setSearching(true);
    const ctl = new AbortController();
    const timer = window.setTimeout(() => {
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
  }, [asked, openVsx]);

  const current = found && found.asked === asked ? found : null;
  const listed = current ? current.results : found && asked ? found.results.filter((ext) => nearMatch(asked, ext)) : [];
  const closest = listed.length > 0 && found?.fallback === true;
  const answered = current !== null && !searching;
  const focusedRow = useRef<Element | null>(null);
  useLayoutEffect(() => {
    if (!focusedRow.current || focusedRow.current.isConnected) return;
    focusedRow.current = null;
    search.current?.focus();
  }, [listed]);

  const more = () => {
    if (!current || searching || current.nextOffset === null || current.more) return;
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
  const other = target === "light" ? "dark" : "light";
  const replacesOther = target !== "both" && clashing && boardActive[other] === clashing.id;
  const confirming = clashing !== null && asking === clashing.id && !restorable(clashing.id, clashing.file);
  const ready = library !== null && !busy && !loadError;
  useLayoutEffect(() => {
    if (confirming) keepRef.current?.focus();
    else if (askBack.current) {
      askBack.current = false;
      replaceRef.current?.focus();
    }
  }, [confirming]);
  const askAllOpen = askingAll && result?.kind === "palettes";
  useLayoutEffect(() => {
    if (askAllOpen) keepAllRef.current?.focus();
  }, [askAllOpen]);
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
      const have = library ?? [];
      const pending = rows.filter((row) => row.prepared.ok && !savedPalette(have, row.source));
      const savedCount = rows.filter((row) => savedPalette(have, row.source)).length;
      const clashes = pending.flatMap((row) => (row.prepared.ok && row.prepared.candidate.clash ? [row.prepared.candidate.clash] : []));
      const lossy = clashes.filter((t) => !restorable(t.id, t.file));
      const painted = clashes.filter((t) => t.id === boardActive.light || t.id === boardActive.dark);
      const askAll = askingAll && clashes.length > 0;
      return (
        <section className="ti-result" aria-labelledby={headId}>
          <h4 id={headId} ref={resultHead} tabIndex={-1}>
            Palettes in {result.title}
          </h4>
          <p className="meta">Point at a palette to preview it on the board. Pick one to open it, or save them all at once.</p>
          <ul className="ti-palettes">
            {rows.map((row, i) => {
              const theme = row.prepared.ok ? row.prepared.candidate.theme : null;
              const problems = row.prepared.ok ? [] : row.prepared.problems.map(problemLine);
              const saved = savedPalette(have, row.source);
              const name = row.prepared.ok ? row.prepared.candidate.file.name : row.label;
              const detail = !theme ? "Refused" : saved ? (saved.name === name ? "In your library" : `In your library as ${saved.name}`) : row.prepared.ok && row.prepared.candidate.clash ? "Name in use" : "";
              return (
                <li key={i}>
                  <button
                    type="button"
                    className="ti-palette"
                    disabled={!ready || !theme}
                    onPointerEnter={() => pointerArmed.current && theme && setHover(theme)}
                    onPointerMove={() => {
                      if (pointerArmed.current) return;
                      pointerArmed.current = true;
                      if (theme) setHover(theme);
                    }}
                    onPointerLeave={() => setHover(null)}
                    onFocus={() => theme && setHover(theme)}
                    onBlur={() => setHover(null)}
                    onClick={() => offer(row.source, true, result)}
                  >
                    {theme ? <Wireframe palette={theme[dark ? "dark" : "light"]} /> : <span className="tp-wire ti-wire-none" aria-hidden="true" />}
                    <span className="ti-palette-name">
                      {row.label}
                      <span className="tp-detail">{detail}</span>
                    </span>
                  </button>
                  {problems.length ? <Problems problems={problems} /> : null}
                </li>
              );
            })}
          </ul>
          {askAll ? (
            <div className="ti-confirm" role="group" aria-label="Palettes whose names are in use">
              <p className="ti-clash">
                {clashes.length === 1 ? `Your library already has a theme named ${names(clashes.map((t) => t.name))}.` : `Your library already has themes named ${names(clashes.map((t) => t.name))}.`} Replace{" "}
                {clashes.length === 1 ? "it" : "them"}, or keep both and save the palettes under new names.
                {painted.length
                  ? ` The board shows ${names(painted.map((t) => t.name))}, so replacing ${painted.length === 1 ? "it" : "them"} changes the board's colors to the new ${painted.length === 1 ? "palette" : "palettes"}.`
                  : null}
              </p>
              {lossy.length ? (
                <p className="ti-warn" role="alert">
                  The saved {names(lossy.map((t) => t.name))} no longer {lossy.length === 1 ? "passes" : "pass"} the board's checks, so Undo cannot bring{" "}
                  {lossy.length === 1 ? "it" : "them"} back after you replace {lossy.length === 1 ? "it" : "them"}. Export {lossy.length === 1 ? "it" : "them"} from Settings &gt; Themes first to keep a copy.
                </p>
              ) : null}
              <div className="ti-acts">
                <button type="button" ref={keepAllRef} className="pbtn" disabled={!ready} onClick={() => void saveAll(result.palettes, result.title, "keep")}>
                  Keep both
                </button>
                <button type="button" className="pbtn conf-go" disabled={!ready} onClick={() => void saveAll(result.palettes, result.title, "replace", new Map(clashes.map((t) => [t.id, t])))}>
                  {lossy.length ? "Replace for good" : "Replace them"}
                </button>
                <button type="button" className="pbtn quiet" onClick={() => setAskingAll(false)}>
                  Cancel
                </button>
              </div>
            </div>
          ) : null}
          {pending.length === 0 && rows.some((row) => row.prepared.ok) ? <p className="meta">Every palette that passes the board's checks is in your library.</p> : null}
          <div className="ti-acts">
            {askAll ? null : (
              <button
                type="button"
                className="pbtn conf-go"
                disabled={!ready || pending.length === 0}
                onClick={() => (clashes.length > 0 ? setAskingAll(true) : void saveAll(result.palettes, result.title, "save"))}
              >
                {pending.length > 0 && savedCount > 0 ? `Save the other ${pending.length === 1 ? "palette" : `${pending.length} palettes`}` : "Save all palettes"}
              </button>
            )}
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
          Only you see this preview. Applying it changes {target === "both" ? "both modes" : `${target} mode`} for everyone.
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
            {replacesOther && ` Replacing it also changes ${other} mode. Keep both to leave ${other} mode as it is.`}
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
        Preview here before saving to the shared library. Import VS Code, base16, base24, T3 Code or board themes.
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
        {closest ? (
          <p className="ti-found-label" id={`${uid}-closest`}>
            Closest matches
          </p>
        ) : null}
        {listed.length > 0 ? (
          <ul
            className="ti-found"
            aria-label="Open VSX themes"
            aria-describedby={closest ? `${uid}-closest` : undefined}
            aria-busy={!answered}
            onFocus={(e) => {
              focusedRow.current = e.target;
            }}
            onBlur={(e) => {
              const row = e.target;
              queueMicrotask(() => {
                if (row.isConnected && focusedRow.current === row) focusedRow.current = null;
              });
            }}
          >
            {listed.map((ext) => {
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
        {current && answered && current.nextOffset !== null ? (
          <button type="button" className="pbtn quiet" disabled={current.more} onClick={more}>
            {current.more ? "Loading…" : "More results"}
          </button>
        ) : null}
      </section>
      <section className="ti-source" aria-labelledby={`${uid}-file`}>
        <h4 id={`${uid}-file`} className="ti-file-head" tabIndex={-1}>From a file</h4>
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
