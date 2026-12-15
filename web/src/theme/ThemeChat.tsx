import { useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type FormEvent, type ReactNode } from "react";
import { isApiError } from "../api/errors";
import type { ThemeRevision } from "../api/generated/ThemeRevision";
import type { ThemeSession } from "../api/generated/ThemeSession";
import type { ThemeSessionClient } from "../api/themes";
import { useOptionalBoardStore } from "../store/react";
import { BUILTIN_IDS } from "./builtins";
import { blockedWhy, droppedBefore, fresher, MAX_REQUEST, MAX_SESSIONS, MAX_TURNS, MAX_REVISIONS, boardTrim, recap, revisionsOf, sameFile, samePalettes, statusLine, turnOpen } from "./chat";
import { newThemeId } from "./editor";
import type { StoredTheme } from "../api/generated/StoredTheme";
import { errorText, READ_GIVE_UP_MS, type Applied, type Notice, type ThemeLibrary } from "./library";
import type { ThemePainter } from "./paint";
import { currentKey, targetMode, themeEntries, type PickTarget, type ThemeEntry } from "./picker";
import { resolveTheme, type ResolvedTheme } from "./resolve";
import type { ThemeFile } from "./schema";
import { Wireframe } from "./Wireframe";
import "./chat.css";

export interface ChatBase {
  basedOn: string | null;
  file: ThemeFile;
}

export interface ThemeChatProps {
  client: ThemeSessionClient;
  library: ThemeLibrary;
  sessions: readonly ThemeSession[] | null;
  sessionId: string | null;
  onSession: (id: string | null) => void;
  base: () => ChatBase | null;
  baseName: string;
  painter: ThemePainter;
  dark: boolean;
  target: PickTarget;
  shown: boolean;
  paint: boolean;
}

interface Shown extends Notice {
  seq: number;
}

const noop = () => () => {};

export function useThemeSessions(): readonly ThemeSession[] | null {
  const store = useOptionalBoardStore();
  return useSyncExternalStore(store ? store.subscribe : noop, () => store?.getState().board?.themeSessions ?? null);
}

const fileKey = (id: string, n: number) => `${id}:${n}`;

const sentFile = (r: ThemeRevision) => r.file as ThemeFile | undefined;

function resolved(file: ThemeFile | undefined): ResolvedTheme | null {
  if (!file) return null;
  try {
    return resolveTheme(file);
  } catch {
    return null;
  }
}

function startError(e: unknown): string {
  return `Could not start a theme session: ${errorText(e)}`;
}

function sendError(e: unknown): string {
  return `Could not send the change: ${errorText(e)}`;
}

function endError(e: unknown): string {
  if (isApiError(e) && e.status === 400) return `T3 did not archive the session's thread, so the session stays: ${errorText(e)}`;
  return `Could not end the session: ${errorText(e)}`;
}

function entryIn(themes: readonly StoredTheme[], id: string): ThemeEntry | null {
  return themeEntries("dispatch", themes).find((e) => e.group === "library" && e.id === id) ?? null;
}

function holding(themes: readonly StoredTheme[], id: string, file: ThemeFile, shown: ResolvedTheme | null, thread: string | null): ThemeEntry | null {
  const free = (e: ThemeEntry) => !e.proposal || (thread !== null && e.proposal.thread === thread);
  const own = entryIn(themes, id);
  if (own?.file && free(own) && (own.proposal ? sameFile(own.file, file) : shown !== null && samePalettes(own.theme, shown))) return own;
  if (!shown) return null;
  return themeEntries("dispatch", themes).find((e) => e.group === "library" && !e.proposal && e.file !== undefined && samePalettes(e.theme, shown)) ?? null;
}

async function readThemes(library: ThemeLibrary): Promise<readonly StoredTheme[]> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), READ_GIVE_UP_MS);
  });
  try {
    const themes = await Promise.race([library.load(), late]);
    if (!themes) throw new Error(library.snapshot().loadError || "Your themes did not load in time");
    return themes;
  } finally {
    clearTimeout(timer);
  }
}

async function inTime<T>(run: (signal: AbortSignal) => Promise<T>): Promise<T> {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(new Error("the board did not answer in time")), READ_GIVE_UP_MS);
  try {
    return await run(ctl.signal);
  } finally {
    clearTimeout(timer);
  }
}

const guarded = (e: unknown) => isApiError(e) && (e.status === 412 || e.status === 400);

function threadLink(session: ThemeSession, text: string): ReactNode {
  return session.link ? (
    <a href={session.link} target="_blank" rel="noreferrer">
      {text}
    </a>
  ) : null;
}

export function ThemeChat({ client, library, sessions, sessionId, onSession, base, baseName, painter, dark, target, shown, paint }: ThemeChatProps) {
  const [local, setLocal] = useState<ThemeSession | null>(null);
  const [files, setFiles] = useState<Readonly<Record<string, ThemeFile>>>({});
  const [stepped, setStepped] = useState<number | null>(null);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [acting, setActing] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState<Shown | null>(null);
  const [previewOn, setPreviewOn] = useState(true);
  const [applied, setApplied] = useState<string | null>(null);
  const [loadError, setLoadError] = useState("");
  const [reload, setReload] = useState(0);
  const [repaint, setRepaint] = useState(0);
  const seen = useRef(new Map<string, ThemeSession>());
  const seq = useRef(0);
  const reread = useRef(false);
  const chosen = useRef(sessionId);
  chosen.current = sessionId;
  const alive = useRef(true);
  const uid = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const listed = sessionId ? sessions?.find((s) => s.id === sessionId) : undefined;
  if (listed) seen.current.set(listed.id, listed);
  const dropped = sessionId !== null && sessions !== null && !listed && seen.current.has(sessionId);
  const live = sessionId ? (fresher(listed, local?.id === sessionId ? local : null) ?? (dropped ? (seen.current.get(sessionId) ?? null) : null)) : null;
  const latest = live?.revisions.at(-1) ?? null;
  const kept = live && stepped !== null ? live.revisions.find((r) => r.n === stepped) : undefined;
  const lost = stepped !== null && live !== null && !kept;
  const selected = kept ?? latest;
  const steppedBack = selected !== null && latest !== null && selected.n !== latest.n;
  const fileOf = (r: ThemeRevision | null) => (r && live ? (sentFile(r) ?? files[fileKey(live.id, r.n)]) : undefined);
  const selectedFile = fileOf(selected);
  const selectedTheme = useMemo(() => resolved(selectedFile), [selectedFile]);
  const previewKey = live && selected ? fileKey(live.id, selected.n) : null;
  const previewing = shown && paint && previewOn && !dropped && selectedTheme !== null && previewKey !== applied;

  const liveId = live?.id ?? null;
  const missing = live && shown ? live.revisions.filter((r) => !r.file && !files[fileKey(live.id, r.n)]).map((r) => r.n) : [];
  const missingKey = missing.join(",");
  useEffect(() => {
    if (!liveId || !missingKey) return;
    const ctl = new AbortController();
    client.get(liveId, { signal: ctl.signal }).then(
      (full) => {
        if (ctl.signal.aborted) return;
        const got = Object.fromEntries(full.revisions.flatMap((r) => (r.file ? [[fileKey(full.id, r.n), r.file as ThemeFile] as const] : [])));
        setFiles((f) => ({ ...f, ...got }));
        setLocal((l) => fresher(full, l?.id === full.id ? l : null));
        setLoadError("");
      },
      (e: unknown) => {
        if (!ctl.signal.aborted) setLoadError(`Could not load the session's drafts: ${errorText(e)}`);
      },
    );
    return () => ctl.abort();
  }, [liveId, missingKey, client, reload]);

  const latestKey = live && latest ? fileKey(live.id, latest.n) : null;
  useEffect(() => {
    if (latestKey) library.refresh();
  }, [latestKey, library]);

  useEffect(() => {
    if (previewing && selectedTheme) painter.preview(selectedTheme, dark);
    else painter.restore();
  }, [previewing, selectedTheme, dark, painter, repaint]);

  useEffect(() => () => painter.restore(), [painter]);

  const say = (n: Notice) => {
    seq.current += 1;
    setNotice({ ...n, seq: seq.current });
  };

  const owns = (entry: ThemeEntry | null): entry is ThemeEntry => !!entry?.proposal?.thread && entry.proposal.thread === live?.thread;

  const leave = () => {
    onSession(null);
    setLoadError("");
    setLocal(null);
    setStepped(null);
    setApplied(null);
    setError("");
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const asked = boardTrim(text);
    if (!asked || sending || acting || lost) return;
    if ([...asked].length > MAX_REQUEST) {
      setError(`A change can be at most ${MAX_REQUEST} characters.`);
      return;
    }
    const following = live !== null && !dropped;
    let start: ChatBase | null = null;
    if (!following) {
      start = base();
      if (!start) {
        setError("Could not start a theme session: the themes have not loaded yet.");
        return;
      }
    }
    setSending(true);
    setError("");
    setNotice(null);
    try {
      const next = following && live ? await client.send(live.id, { request: asked, ...(steppedBack && selected ? { revision: selected.n } : {}) }) : await client.start({ request: asked, basedOn: start!.basedOn, theme: start!.file });
      if (!alive.current) return;
      if (!following) {
        if (chosen.current !== sessionId) {
          setText((now) => (boardTrim(now) === asked ? "" : now));
          return;
        }
        onSession(next.id);
      }
      setLocal(next);
      setStepped(null);
      setApplied(null);
      setPreviewOn(true);
      setText((now) => (boardTrim(now) === asked ? "" : now));
    } catch (err) {
      if (alive.current) setError(following ? sendError(err) : startError(err));
    } finally {
      if (alive.current) setSending(false);
    }
  };

  const apply = async () => {
    if (!live || !selected || acting || sending) return;
    const file = selectedFile;
    if (!file) {
      say({ text: `Could not apply draft ${selected.n}: its colors have not loaded yet.`, undo: null, fail: true });
      return;
    }
    setActing(true);
    setError("");
    const since = library.pickCount;
    const overtaken = () => library.pickCount !== since;
    try {
      let match = reread.current ? null : holding(library.snapshot().themes ?? [], selected.theme, file, selectedTheme, live.thread);
      let themes: readonly StoredTheme[] = [];
      if (!match) {
        themes = await readThemes(library);
        if (!alive.current) return;
        reread.current = false;
        match = holding(themes, selected.theme, file, selectedTheme, live.thread);
      }
      let done: Applied;
      if (overtaken()) {
        done = { text: `Did not apply ${selected.name}: a newer theme choice on this page came first.`, undo: null, fail: true, ok: false };
      } else if (match) {
        const current = currentKey(library.snapshot().active, targetMode(target, dark) === "dark");
        done = await library.apply(match, target, painter, dark, current);
      } else {
        const id = newThemeId(file.name, BUILTIN_IDS, themes.map((t) => t.id));
        const saved = await library.track(() => library.writer.save(id, file, { create: true }));
        if (!alive.current || overtaken()) {
          library.keep(saved.theme);
          if (alive.current) say({ text: `Saved ${saved.theme.name} to your themes, but did not apply it: a newer theme choice on this page came first.`, undo: null, fail: true });
          return;
        }
        done = await library.saved(saved, { id: null, version: null, baseName: file.name, file, seeded: false }, target, painter, dark);
      }
      if (!alive.current) return;
      if (done.ok) setApplied(previewKey);
      else {
        reread.current = true;
        setRepaint((n) => n + 1);
      }
      say(done);
    } catch (e) {
      reread.current = true;
      if (!alive.current) return;
      setRepaint((n) => n + 1);
      say({ text: `Could not apply ${selected.name}: ${errorText(e)}`, undo: null, fail: true });
    } finally {
      if (alive.current) setActing(false);
    }
  };

  const end = async (discard: boolean) => {
    if (!live || acting || sending) return;
    const known = fileOf(latest);
    setActing(true);
    setError("");
    try {
      let draft: ThemeEntry | null = null;
      let kept: string | null = null;
      let before: readonly StoredTheme[] = [];
      if (discard && latest) {
        let themes: readonly StoredTheme[];
        try {
          themes = await readThemes(library);
          before = themes;
        } catch (e) {
          if (alive.current) setError(`Could not read Your themes, so nothing was discarded: ${errorText(e)}`);
          return;
        }
        if (!alive.current) return;
        let now: ThemeSession;
        try {
          now = await inTime((signal) => client.get(live.id, { signal }));
        } catch (e) {
          if (alive.current) setError(`Could not read the session, so nothing was discarded: ${errorText(e)}`);
          return;
        }
        if (!alive.current) return;
        const newest = now.revisions.at(-1);
        const entry = entryIn(themes, latest.theme);
        if (newest && newest.n !== latest.n) kept = newest.name;
        else if (owns(entry)) {
          if (known && entry.file && sameFile(entry.file, known)) draft = entry;
          else kept = entry.name;
        }
      }
      try {
        await client.end(live.id);
      } catch (e) {
        if (!isApiError(e) || e.status !== 404) {
          if (alive.current) setError(endError(e));
          return;
        }
      }
      const seenBefore = (e: ThemeEntry) => before.some((t) => t.id === e.id && t.version === e.version);
      const reread = async (): Promise<readonly StoredTheme[] | null> => {
        try {
          return await readThemes(library);
        } catch {
          return null;
        }
      };
      const arrived = (names: string[]) => (names.length === 0 ? "" : ` The agent proposed ${names.join(", ")} while the session was ending, so ${names.length === 1 ? "it stays" : "they stay"} in Your themes.`);
      let done: Notice = { text: "Ended the theme session. Its drafts stay in Your themes.", undo: null, fail: false };
      if (discard) {
        let why = latest ? `its newest draft, ${latest.name}, was no longer an unapplied draft of this session` : "the session had proposed no draft yet";
        let fail = false;
        let deleted: ThemeEntry | null = null;
        let unsure: unknown = null;
        let unknown = "";
        if (draft?.id) {
          try {
            await library.discard(draft.id, draft.version ? { version: draft.version } : undefined);
            deleted = draft;
          } catch (e) {
            if (guarded(e)) why = `${draft.name} changed after Discard read it`;
            else unsure = e;
          }
        } else if (kept) {
          why = `${kept} is not the draft shown here`;
        }
        const after = await reread();
        const late = after ? themeEntries("dispatch", after).filter((e) => e.group === "library" && owns(e) && !seenBefore(e)).map((e) => e.name) : [];
        if (draft && unsure !== null) {
          const row = after ? (after.find((t) => t.id === draft.id) ?? null) : undefined;
          if (row === undefined) unknown = `Ended the theme session, but Discard could not confirm whether ${draft.name} was deleted: ${errorText(unsure)}.`;
          else if (row === null) unknown = `Ended the theme session. ${draft.name} is no longer in Your themes, though Discard got no answer to its delete: ${errorText(unsure)}.${arrived(late)}`;
          else if (row.version === draft.version) {
            fail = true;
            why = `${draft.name} could not be deleted: ${errorText(unsure)}`;
          } else unknown = `Ended the theme session. Discard got no answer to its delete, and Your themes now hold another version of ${row.name}: ${errorText(unsure)}.${arrived(late)}`;
        }
        done = deleted
          ? { text: `Discarded the draft ${deleted.name} and ended the theme session.${arrived(late)}`, undo: null, fail: false }
          : unknown
            ? { text: unknown, undo: null, fail: true }
            : { text: `Ended the theme session without deleting a draft, because ${why}.${arrived(late)}`, undo: null, fail };
      }
      if (!alive.current) return;
      leave();
      say(done);
    } finally {
      if (alive.current) setActing(false);
    }
  };

  const undo = async () => {
    const action = notice?.undo;
    if (!action || acting) return;
    setActing(true);
    try {
      const done = await library.undo(action, painter, dark);
      if (alive.current) say(done);
    } finally {
      if (alive.current) setActing(false);
    }
  };

  const status = notice ? (
    <div className={`ti-status${notice.fail ? " is-fail" : ""}`} role={notice.fail ? "alert" : "status"}>
      <span key={notice.seq}>{notice.text}</span>
      {notice.undo ? (
        <button type="button" className="pbtn" disabled={acting} onClick={() => void undo()}>
          Undo
        </button>
      ) : null}
    </div>
  ) : null;

  const errorLine = error ? (
    <p className="tp-note is-fail" role="alert">
      {error}
    </p>
  ) : null;

  const loadLine = loadError && missingKey ? (
    <p className="tp-note is-fail" role="alert">
      {loadError}{" "}
      <button
        type="button"
        className="pbtn quiet"
        onClick={() => {
          setLoadError("");
          setReload((n) => n + 1);
        }}
      >
        Retry
      </button>
    </p>
  ) : null;

  const inputId = `${uid}-ask`;
  const blocked = live && !dropped ? (blockedWhy(live) ?? (lost ? `Draft ${stepped} is gone: a session keeps its last ${MAX_REVISIONS}. Pick a draft to start the next change from.` : null)) : null;
  const form = (label: string, placeholder: string) => (
    <form className="tp-ai-form" onSubmit={(e) => void submit(e)}>
      <label className="sr" htmlFor={inputId}>
        {label}
      </label>
      <input
        id={inputId}
        className="tp-search tp-ai-input"
        type="text"
        placeholder={placeholder}
        autoComplete="off"
        value={text}
        readOnly={sending || acting}
        disabled={blocked !== null}
        onChange={(e) => setText(e.target.value)}
      />
      <button type="submit" className="pbtn" disabled={sending || acting || blocked !== null || !boardTrim(text)}>
        {sending ? "Sending…" : "Send"}
      </button>
    </form>
  );

  if (!sessionId || !live) {
    const others = sessions ?? [];
    return (
      <section className="tc" aria-labelledby={`${uid}-h`}>
        <h4 id={`${uid}-h`}>Theme chat</h4>
        <p className="meta">Describe a change and keep adjusting it with one agent. It starts from {baseName}, and each draft shows on the board as it lands.</p>
        {status}
        {form("Describe a theme change", "Warmer, more contrast on muted text…")}
        {errorLine}
        {others.length >= MAX_SESSIONS ? <p className="meta">The board keeps {MAX_SESSIONS} theme sessions. Starting another ends the oldest one with no change running.</p> : null}
        {others.length > 0 ? (
          <ul className="tc-sessions" aria-label="Theme sessions">
            {others.map((s) => (
              <li key={s.id} className="tc-session">
                <span className="tl-text">
                  <span className="tl-name">{recap(s.turns[0]?.text ?? "Theme session")}</span>
                  <span className="meta">
                    {s.turns.length === 1 ? "1 change" : `${s.turns.length} changes`}, {s.revisions.length === 1 ? "1 draft" : `${s.revisions.length} drafts`}. {turnOpen(s.status) ? statusLine(s.status) : ""}
                  </span>
                </span>
                <button type="button" className="pbtn quiet" aria-label={`Continue ${recap(s.turns[0]?.text ?? "theme session")}`} disabled={sending || acting} onClick={() => onSession(s.id)}>
                  Continue
                </button>
              </li>
            ))}
          </ul>
        ) : null}
      </section>
    );
  }

  const wire = (r: ThemeRevision) => {
    const t = resolved(fileOf(r));
    return t ? <Wireframe palette={t[dark ? "dark" : "light"]} /> : <span className="tc-wire-wait" aria-hidden="true" />;
  };

  const gap = droppedBefore(live.revisions);

  return (
    <section className="tc" aria-labelledby={`${uid}-h`}>
      <div className="tc-head">
        <h4 id={`${uid}-h`}>Theme chat</h4>
        <span className="meta">
          {live.turns.length} of {MAX_TURNS} changes{live.link ? ", " : ""}
          {threadLink(live, "open its thread")}
        </span>
        <span className="tl-acts">
          <button type="button" className="pbtn quiet" disabled={acting || sending} onClick={leave}>
            New session
          </button>
          <button type="button" className="pbtn quiet" disabled={acting || sending || dropped} onClick={() => void end(false)}>
            End session
          </button>
        </span>
      </div>
      {dropped ? (
        <div className="ti-status is-fail" role="alert">
          <span>This session is no longer on the board: it was ended elsewhere, or dropped because the board keeps {MAX_SESSIONS} sessions.</span>
          <button type="button" className="pbtn" onClick={leave}>
            Start a new session
          </button>
        </div>
      ) : null}
      <ol className="tc-turns" aria-label="Changes in this session">
        {live.turns.map((turn) => {
          const drafts = revisionsOf(live, turn.n);
          return (
            <li key={turn.n} className="tc-turn">
              <p className="tc-you">
                <span className="tc-who">You</span>
                {turn.text}
              </p>
              <p className="tc-agent">
                <span className="tc-who">Agent</span>
                {turn.reply ?? statusLine(turn.status)}
              </p>
              {drafts.length > 0 ? (
                <span className="tc-drafts" role="group" aria-label={`Drafts from change ${turn.n}`}>
                  {drafts.map((r) => (
                    <button
                      key={r.n}
                      type="button"
                      className="tc-draft"
                      aria-pressed={selected?.n === r.n}
                      aria-label={`Draft ${r.n}: ${r.name}${r.n === latest?.n ? ", latest" : ""}`}
                      onClick={() => {
                        setStepped(r.n === latest?.n ? null : r.n);
                        setApplied(null);
                        setPreviewOn(true);
                      }}
                    >
                      {wire(r)}
                      <span>Draft {r.n}</span>
                    </button>
                  ))}
                </span>
              ) : null}
            </li>
          );
        })}
      </ol>
      <p className="sr" role="status">
        {turnOpen(live.status) ? statusLine(live.status) : latest ? `Draft ${latest.n}: ${latest.name}.` : ""}
      </p>
      {gap ? (
        <p className="meta">
          Drafts before draft {gap} are gone: a session keeps its last {MAX_REVISIONS}.
        </p>
      ) : null}
      {selected ? (
        <div className="tc-pick" aria-label="Shown draft" role="group">
          {wire(selected)}
          <span className="tl-text">
            <span className="tl-name">{selected.name}</span>
            <span className="meta">
              Draft {selected.n}
              {steppedBack ? ". Your next change starts from this draft." : ", the latest."}
              {previewing ? " Shown on the board." : ""}
            </span>
          </span>
          <span className="tl-acts">
            {steppedBack ? (
              <button type="button" className="pbtn quiet" onClick={() => setStepped(null)}>
                Back to latest
              </button>
            ) : null}
            {paint ? (
              <button type="button" className="pbtn quiet" aria-pressed={previewOn} disabled={previewKey === applied} onClick={() => setPreviewOn((on) => !on)}>
                Preview
              </button>
            ) : null}
            <button type="button" className="pbtn quiet" disabled={acting || sending || dropped} onClick={() => void end(true)}>
              Discard
            </button>
            <button type="button" className="pbtn" disabled={acting || sending || dropped} onClick={() => void apply()}>
              Apply
            </button>
          </span>
        </div>
      ) : null}
      {status}
      {dropped ? null : form("Next change", steppedBack ? `Change draft ${selected?.n ?? ""}…` : "Next change: warmer, more contrast…")}
      {blocked ? <p className="meta tc-blocked">{blocked}</p> : null}
      {loadLine}
      {errorLine}
    </section>
  );
}
