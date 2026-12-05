import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { Icon } from "../layout/icons";
import { holdKeys } from "../shell/keys";
import { useBoardStore } from "../store/react";
import type { PrefStorage } from "../theme/prefs";
import { browserEnv, Dictation, PHASE_WORD, type DictSnapshot, type SlotSpec } from "./dictation";
import "./voice.css";

const DictContext = createContext<Dictation | null>(null);

function boardWords(board: { tree: readonly unknown[]; contexts: readonly { name?: string | null }[] } | null): string[] {
  const out: string[] = [];
  for (const raw of board?.tree ?? []) {
    if (!raw || typeof raw !== "object") continue;
    const t = raw as { repo?: unknown; project?: { title?: unknown } | null };
    if (typeof t.repo === "string") out.push(t.repo.split("/").pop() ?? "");
    if (t.project && typeof t.project.title === "string") out.push(t.project.title);
  }
  for (const c of board?.contexts ?? []) if (c.name) out.push(c.name);
  return out;
}

export interface VoiceProviderProps {
  storage: PrefStorage | null;
  children: ReactNode;
  dictation?: Dictation;
}

export function VoiceProvider({ storage, children, dictation }: VoiceProviderProps) {
  const store = useBoardStore();
  const [said, setSaid] = useState({ polite: "", loud: "" });
  const [ctl] = useState(
    () =>
      dictation ??
      new Dictation(
        browserEnv(store.voice, {
          words: () => boardWords(store.getState().board),
          storage,
          announce: (text, urgent) => setSaid(urgent ? { polite: "", loud: text } : { polite: text, loud: "" }),
        }),
      ),
  );
  const snap = useSyncExternalStore(ctl.subscribe, ctl.getSnapshot);
  const live = !!snap.session;

  useEffect(() => holdKeys(() => ctl.active() !== null), [ctl]);

  useEffect(() => {
    if (!live) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      ctl.cancel();
    };
    const onLeave = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("beforeunload", onLeave);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("beforeunload", onLeave);
    };
  }, [live, ctl]);

  return (
    <DictContext.Provider value={ctl}>
      {children}
      <p className="sr" role="status" aria-live="polite">
        {said.polite}
      </p>
      <p className="sr" aria-live="assertive">
        {said.loud}
      </p>
    </DictContext.Provider>
  );
}

export function useDictation(): Dictation {
  const d = useContext(DictContext);
  if (!d) throw new Error("useDictation needs a VoiceProvider above it");
  return d;
}

export function useDictSnapshot(): DictSnapshot {
  const d = useDictation();
  return useSyncExternalStore(d.subscribe, d.getSnapshot);
}

export function useOptionalDictation(): Dictation | null {
  return useContext(DictContext);
}

const NO_DICT: DictSnapshot = { status: null, clean: true, session: null, notes: {} };
const noSub = () => () => {};
const noSnap = () => NO_DICT;

export function useOptionalDictSnapshot(): DictSnapshot {
  const d = useContext(DictContext);
  return useSyncExternalStore(d?.subscribe ?? noSub, d?.getSnapshot ?? noSnap);
}

export interface DictSlots {
  live: string | null;
  noted: ReadonlySet<string>;
}

const noSlots = () => "";

export function useDictSlots(): DictSlots {
  const d = useContext(DictContext);
  const key = useSyncExternalStore(
    d?.subscribe ?? noSub,
    d
      ? () => {
          const s = d.getSnapshot();
          return [s.session?.slot ?? "", ...Object.keys(s.notes)].join("\n");
        }
      : noSlots,
  );
  return useMemo(() => {
    const [live = "", ...noted] = key.split("\n");
    return { live: live || null, noted: new Set(noted) };
  }, [key]);
}

export function useDictSlot(id: string, spec: SlotSpec): void {
  const d = useContext(DictContext);
  const ref = useRef(spec);
  useLayoutEffect(() => {
    ref.current = spec;
  });
  useEffect(
    () =>
      d?.register(id, {
        get label() {
          return ref.current.label;
        },
        get later() {
          return ref.current.later;
        },
        read: () => ref.current.read(),
        write: (v, c) => ref.current.write(v, c),
        submit: () => ref.current.submit(),
        focus: () => ref.current.focus(),
        holds: (el) => ref.current.holds(el),
        inst: () => ref.current.inst?.() ?? null,
        blocked: () => ref.current.blocked?.() ?? "",
        words: () => ref.current.words?.() ?? [],
      }),
    [d, id],
  );
}

export function MicButton({ slot, label, className = "" }: { slot: string; label: string; className?: string }) {
  const d = useDictation();
  const snap = useDictSnapshot();
  const mine = snap.session?.slot === slot;
  const why = mine ? "" : d.why(slot);
  return (
    <button
      type="button"
      className={`mic ${className}`.trim()}
      data-mic=""
      aria-pressed={mine}
      aria-disabled={why ? "true" : undefined}
      aria-label={mine ? "Stop dictating" : why ? `${label}, unavailable: ${why}` : label}
      title={mine ? "Stop dictating (Esc cancels)" : why ? `Dictation unavailable: ${why}` : "Dictate"}
      onClick={() => void d.toggle(slot)}
    >
      <Icon name={mine ? "stop" : "mic"} />
    </button>
  );
}

function clock(started: number, now: number): string {
  const secs = Math.max(0, Math.floor((now - started) / 1000));
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

export function DictBox({ slot, onFocusField }: { slot: string; onFocusField: () => void }) {
  const d = useDictation();
  const snap = useDictSnapshot();
  const s = snap.session?.slot === slot ? snap.session : null;
  const n = s ? null : (snap.notes[slot] ?? null);
  if (!s && !n) return null;
  const rec = s?.phase === "recording";
  const tone = s ? (rec ? undefined : "work") : n!.tone;
  const word = s ? PHASE_WORD[s.phase] : n!.tone === "bad" ? "Not inserted" : "Dictation";
  return (
    <div className="dict" role="group" aria-label="Dictation" data-dict={slot}>
      <span className="dict-pill" data-tone={tone}>
        <span>{word}</span>
        {rec ? <span className="num">{clock(s.started, Date.now())}</span> : null}
        {rec ? (
          <span className="dict-level" aria-hidden="true">
            <span style={{ width: `${s.level}%` }} />
          </span>
        ) : null}
      </span>
      {s?.preview && (s.preview.committed || s.preview.tentative) ? (
        <p className="dict-prev">
          {s.preview.committed}
          {s.preview.tentative ? <span className="tent">{s.preview.tentative}</span> : null}
        </p>
      ) : null}
      {(s ? s.hint : n!.text) ? <p className="dict-msg">{s ? s.hint : n!.text}</p> : null}
      <span className="dict-acts">
        {s && (s.phase === "starting" || rec) ? (
          <button
            type="button"
            className="dbtn"
            onClick={() => {
              onFocusField();
              d.stop();
            }}
          >
            Stop
          </button>
        ) : null}
        {s ? (
          <button type="button" className="dbtn dquiet" onClick={() => d.cancel()}>
            Cancel
          </button>
        ) : null}
        {s?.phase === "cleaning" ? (
          <button type="button" className="dbtn dquiet" onClick={() => d.skip()}>
            Skip cleanup
          </button>
        ) : null}
        {n?.retry ? (
          <button type="button" className="dbtn" onClick={() => d.retry(slot)}>
            Retry
          </button>
        ) : null}
        {n ? (
          <button type="button" className="dbtn dquiet" onClick={() => d.closeNote(slot)}>
            Close
          </button>
        ) : null}
      </span>
      {s ? (
        <label className="dict-clean" title="T3 Code fixes punctuation and filler words before the text goes in">
          <input type="checkbox" checked={snap.clean} onChange={(e) => d.setClean(e.target.checked)} />
          Clean up
        </label>
      ) : null}
    </div>
  );
}
