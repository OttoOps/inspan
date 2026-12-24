import { isApiError } from "../api/errors";
import type { VoiceStatus } from "../api/generated/VoiceStatus";
import { plain } from "../panes/markdown";
import type { VoiceApi } from "../store/store";

export const CLEAN_KEY = "t3board.dictation.cleanup";
export const STATUS_MS = 30000;
export const WINDOW = 2;
export const WAIT_MS = 120000;
export const NOTE_MS = 8000;
export const FLUSH_MS = 1500;
export const TICK_MS = 250;
export const MAX_SECONDS = 300;
export const WORKLET_URL = "/pcm-worklet.js";
export const MOVED = "This decision changed while you dictated. Check the reply still fits before you send it.";
export const MIC_GONE = "The microphone disconnected.";
export const PHASE_WORD = { starting: "Starting", recording: "Recording", finishing: "Transcribing", cleaning: "Cleaning up" } as const;

export type Phase = keyof typeof PHASE_WORD;
type Mode = "stream" | "once";

export interface Word {
  term: string;
  aliases: string[];
}

export interface SpeechOptions {
  speechLanguage: string;
  speechTranslateToEnglish: boolean;
  speechCustomWords: Word[];
  speechRemoveFillerWords: boolean;
  speechSilenceFiltering: boolean;
}

interface Retry {
  chunks: Float32Array[];
  samples: number;
  options: SpeechOptions;
  words: Word[];
  inst: string | null;
}

export interface Note {
  tone: "bad" | "note";
  text: string;
  retry: Retry | null;
}

export interface Preview {
  committed: string;
  tentative: string;
}

export interface SessionView {
  slot: string;
  phase: Phase;
  hint: string;
  started: number;
  level: number;
  preview: Preview | null;
}

export interface DictSnapshot {
  status: VoiceStatus | null;
  clean: boolean;
  session: SessionView | null;
  notes: Readonly<Record<string, Note>>;
}

export interface FieldState {
  value: string;
  start: number;
  end: number;
}

export interface SlotSpec {
  label: string;
  read(): FieldState | null;
  write(value: string, caret: number): void;
  submit(): void;
  focus(): void;
  holds(el: Element): boolean;
  later?: string;
  inst?(): string | null;
  blocked?(): string;
  words?(): readonly (string | null | undefined)[];
}

export interface PortLike {
  onmessage: ((e: { data: unknown }) => void) | null;
  postMessage(m: unknown): void;
}

export interface NodeLike {
  port: PortLike;
  connect(dest: unknown): void;
  disconnect(): void;
}

export interface SourceLike {
  connect(dest: unknown): void;
  disconnect(): void;
}

export interface ContextLike {
  state: string;
  destination: unknown;
  audioWorklet: { addModule(url: string): Promise<void> };
  createMediaStreamSource(s: MediaStreamLike): SourceLike;
  resume(): Promise<void>;
  close(): Promise<void>;
}

export interface TrackLike {
  onended: ((ev: Event) => void) | null;
  stop(): void;
}

export interface MediaStreamLike {
  getTracks(): TrackLike[];
}

export interface SocketLike {
  readyState: number;
  binaryType: string;
  onopen: (() => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
  onclose: (() => void) | null;
  send(data: string | ArrayBufferLike | ArrayBufferView): void;
  close(): void;
}

export interface DictEnv {
  voice: VoiceApi;
  words(): readonly (string | null | undefined)[];
  capReason(): string;
  getUserMedia(c: MediaStreamConstraints): Promise<MediaStreamLike>;
  audioContext(): ContextLike;
  workletNode(ctx: ContextLike): NodeLike;
  socket(url: string): SocketLike;
  wsUrl(ticket: string): string;
  storage: { getItem(k: string): string | null; setItem(k: string, v: string): void } | null;
  announce(text: string, urgent?: boolean): void;
  activeElement(): Element | null;
  now(): number;
}

interface Session {
  slot: string;
  phase: Phase;
  mode: Mode;
  chunks: Float32Array[];
  queue: Float32Array[];
  samples: number;
  inflight: number;
  words: Word[];
  inst: string | null;
  options: SpeechOptions;
  hint: string;
  started: number;
  level: number;
  preview: Preview | null;
  media?: MediaStreamLike | null;
  ctx?: ContextLike | null;
  src?: SourceLike | null;
  node?: NodeLike | null;
  ws?: SocketLike | null;
  ready?: boolean;
  final?: boolean;
  lost?: string;
  gone?: boolean;
  captured?: boolean;
  capped?: boolean;
  finishSent?: boolean;
  submitAfter?: boolean;
  watch?: ReturnType<typeof setTimeout>;
  tick?: ReturnType<typeof setTimeout>;
  flushWait?: ReturnType<typeof setTimeout>;
  skip?: ((v: null) => void) | null;
}

type StreamMsg = { type?: string; text?: unknown; message?: unknown };

export function statusReason(st: VoiceStatus | null): string {
  if (!st) return "";
  if (!st.available) return plain(st.reason ?? "") || "T3 Code cannot transcribe speech right now";
  if (st.state === "missing-model") return "no speech model is installed; add one in T3 Code under Settings, Voice";
  return "";
}

export function micError(e: unknown): string {
  const n = e && typeof e === "object" ? (e as { name?: unknown }).name : null;
  if (n === "NotAllowedError" || n === "SecurityError") return "The microphone is blocked. Allow it for this page in the browser's site settings, then try again.";
  if (n === "NotFoundError" || n === "OverconstrainedError") return "No microphone was found. Connect one and try again.";
  if (n === "NotReadableError") return "Another app is using the microphone. Close it and try again.";
  const msg = e && typeof e === "object" ? (e as { message?: unknown }).message : null;
  return `The microphone did not start: ${typeof msg === "string" && msg ? msg : "unknown error"}.`;
}

export function pcmBody(options: SpeechOptions, chunks: readonly Float32Array[]): Uint8Array {
  const opts = new TextEncoder().encode(JSON.stringify(options));
  let n = 0;
  for (const c of chunks) n += c.byteLength;
  const out = new Uint8Array(4 + opts.length + n);
  new DataView(out.buffer).setUint32(0, opts.length, true);
  out.set(opts, 4);
  let at = 4 + opts.length;
  for (const c of chunks) {
    out.set(new Uint8Array(c.buffer, c.byteOffset, c.byteLength), at);
    at += c.byteLength;
  }
  return out;
}

export function customWords(raw: readonly (string | null | undefined)[]): Word[] {
  const out: Word[] = [];
  const seen = new Set<string>();
  for (const r of raw) {
    const w = String(r || "")
      .replace(/\s+/g, " ")
      .trim();
    if (w.length < 2 || w.length > 50 || out.length >= 100) continue;
    const k = w.normalize("NFC").toLocaleLowerCase();
    if (seen.has(k)) continue;
    seen.add(k);
    out.push({ term: w, aliases: [] });
  }
  return out;
}

export function insertText(f: FieldState, text: string): { value: string; caret: number } {
  const before = f.value.slice(0, f.start);
  const after = f.value.slice(f.end);
  let t = text;
  if (before && !/\s$/.test(before) && !/^[,.;:!?)\]]/.test(t)) t = ` ${t}`;
  if (after && !/^[\s,.;:!?)\]]/.test(after)) t += " ";
  return { value: before + t + after, caret: before.length + t.length };
}

export function draftContext(f: FieldState): { text: string; selection: { start: number; end: number } } {
  const before = f.value.slice(Math.max(0, f.start - 1024), f.start);
  const sel = f.value.slice(f.start, Math.min(f.end, f.start + 1024));
  return { text: before + sel + f.value.slice(f.end, f.end + 1024), selection: { start: before.length, end: before.length + sel.length } };
}

function errMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export class Dictation {
  private readonly env: DictEnv;
  private readonly slots = new Map<string, SlotSpec>();
  private readonly held = new Map<string, string>();
  private readonly listeners = new Set<() => void>();
  private s: Session | null = null;
  private notes: Record<string, Note> = {};
  private status: VoiceStatus | null = null;
  private statusAt = 0;
  private probing: Promise<VoiceStatus | null> | null = null;
  private clean = true;
  private snap: DictSnapshot;

  constructor(env: DictEnv) {
    this.env = env;
    try {
      this.clean = env.storage?.getItem(CLEAN_KEY) !== "off";
    } catch {
      this.clean = true;
    }
    this.snap = this.build();
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): DictSnapshot => this.snap;

  register(id: string, spec: SlotSpec): () => void {
    this.slots.set(id, spec);
    return () => {
      if (this.slots.get(id) !== spec) return;
      if (this.s?.slot === id) this.cancel();
      this.slots.delete(id);
      this.held.delete(id);
      if (this.notes[id]) {
        const { [id]: _, ...rest } = this.notes;
        this.notes = rest;
        this.emit();
      }
    };
  }

  active(): string | null {
    return this.s?.slot ?? null;
  }

  why(id: string): string {
    if (this.s) return this.s.slot === id ? "" : "another dictation is running";
    return this.blocked(id);
  }

  private blocked(id: string): string {
    return this.slots.get(id)?.blocked?.() || this.env.capReason() || statusReason(this.status);
  }

  typed(id: string): void {
    if (this.s?.slot !== id) this.held.delete(id);
  }

  setClean(on: boolean): void {
    this.clean = on;
    try {
      this.env.storage?.setItem(CLEAN_KEY, on ? "on" : "off");
    } catch {
      return;
    } finally {
      this.emit();
      this.env.announce(on ? "Transcripts get cleaned up before they go in." : "Transcripts go in as heard.");
    }
  }

  closeNote(id: string): void {
    this.setNote(id, null);
    this.slots.get(id)?.focus();
  }

  probe(force = false): Promise<VoiceStatus | null> {
    if (this.env.capReason()) {
      this.emit();
      return Promise.resolve(null);
    }
    if (this.probing) return this.probing;
    if (!force && this.status && this.env.now() - this.statusAt < STATUS_MS) return Promise.resolve(this.status);
    this.probing = this.env.voice
      .status()
      .then(
        (st): VoiceStatus | null => st ?? { available: false, reason: "Inspan sent no voice status" },
        (e: unknown): VoiceStatus | null => {
          if (isApiError(e)) {
            if (e.kind === "auth") return null;
            if (e.kind === "network") return { available: false, reason: "Inspan could not be reached" };
            return { available: false, reason: `Inspan answered ${e.status} for the voice status` };
          }
          return { available: false, reason: "Inspan could not be reached" };
        },
      )
      .then((st) => {
        this.probing = null;
        if (st) {
          this.status = st;
          this.statusAt = this.env.now();
        }
        this.emit();
        return st;
      });
    return this.probing;
  }

  async toggle(id: string): Promise<void> {
    const cur = this.s;
    if (cur && cur.slot === id) {
      if (cur.phase === "starting" || cur.phase === "recording") this.stop();
      return;
    }
    if (cur) {
      this.env.announce("Finish the dictation in progress first.");
      return;
    }
    const slot = this.slots.get(id);
    if (!slot) return;
    const own = slot.blocked?.() ?? "";
    if (own) {
      const text = `Dictation is unavailable: ${own}.`;
      if (this.notes[id]) this.env.announce(text);
      else this.note(id, text);
      return;
    }
    const why = this.blocked(id);
    if (why && !statusReason(this.status)) return this.note(id, `Dictation is unavailable: ${why}.`);
    const words = customWords([...(slot.words?.() ?? []), ...this.env.words()]);
    const s: Session = {
      slot: id,
      phase: "starting",
      mode: "stream",
      chunks: [],
      queue: [],
      samples: 0,
      inflight: 0,
      words,
      inst: this.held.get(id) ?? slot.inst?.() ?? null,
      options: { speechLanguage: "auto", speechTranslateToEnglish: false, speechCustomWords: words, speechRemoveFillerWords: true, speechSilenceFiltering: true },
      hint: "Allow the microphone if the browser asks.",
      started: 0,
      level: 0,
      preview: null,
    };
    this.s = s;
    this.setNote(id, null, true);
    this.emit();
    const st = await this.probe(!!statusReason(this.status) || !this.status);
    if (this.s !== s) return;
    const off = st ? statusReason(st) : "Inspan could not read T3 Code's voice status";
    if (off) return this.fail(s, `Dictation is unavailable: ${off}.`);
    s.mode = st?.supportsStreaming || st?.supportsBufferedStreaming ? "stream" : "once";
    try {
      await this.capture(s);
    } catch (e) {
      if (this.s === s) this.fail(s, micError(e));
      return;
    }
    if (this.s !== s) return;
    s.phase = "recording";
    s.started = this.env.now();
    s.hint = s.mode === "once" ? "Transcribes when you stop." : "";
    this.emit();
    this.tick(s);
    this.env.announce("Recording. Stop to insert the text, Esc to cancel.");
    if (s.mode === "stream") void this.openStream(s);
  }

  stop(): void {
    const s = this.s;
    if (!s) return;
    if (s.phase === "starting") return this.cancel();
    if (s.phase !== "recording") return;
    s.phase = "finishing";
    if (s.gone) this.env.announce(`${MIC_GONE} Transcribing.`, true);
    else if (!s.lost) {
      s.hint = "";
      this.env.announce("Transcribing.");
    }
    this.emit();
    if (!s.node) return this.captured(s);
    s.node.port.postMessage("flush");
    s.flushWait = setTimeout(() => this.captured(s), FLUSH_MS);
  }

  cancel(quiet = false): void {
    const s = this.s;
    if (!s) return;
    const moved = this.moved(s);
    this.setNote(s.slot, moved ? { tone: "bad", text: MOVED, retry: null } : null, true);
    this.release(s);
    if (!quiet) this.env.announce(`Dictation cancelled. Your text is unchanged.${moved ? ` ${MOVED}` : ""}`);
  }

  skip(): void {
    const s = this.s;
    if (s && s.phase === "cleaning" && s.skip) s.skip(null);
  }

  retry(id: string): void {
    const r = this.notes[id]?.retry;
    if (!r || this.s) return;
    const s: Session = {
      slot: id,
      phase: "finishing",
      mode: "once",
      captured: true,
      chunks: r.chunks,
      samples: r.samples,
      queue: [],
      inflight: 0,
      options: r.options,
      words: r.words,
      inst: r.inst,
      hint: "",
      started: 0,
      level: 0,
      preview: null,
    };
    this.s = s;
    this.setNote(id, null, true);
    this.emit();
    this.env.announce("Transcribing again.");
    void this.once(s);
  }

  submitLater(id: string): boolean {
    const s = this.s;
    if (!s || s.slot !== id) return false;
    if (s.phase === "starting") {
      const moved = this.moved(s);
      this.cancel();
      return moved;
    }
    s.submitAfter = true;
    if (s.phase === "recording") this.stop();
    const later = this.slots.get(id)?.later ?? "Asks once the text is in.";
    s.hint = s.gone ? `${MIC_GONE} ${later}` : later;
    this.emit();
    return true;
  }

  stopIf(test: (id: string) => boolean): void {
    if (this.s && test(this.s.slot)) this.stop();
  }

  private async capture(s: Session): Promise<void> {
    s.media = await this.env.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
    if (this.s !== s) return this.unplug(s);
    for (const t of s.media.getTracks()) t.onended = () => this.micGone(s);
    const ctx = (s.ctx = this.env.audioContext());
    await ctx.audioWorklet.addModule(WORKLET_URL);
    if (this.s !== s) return this.unplug(s);
    s.src = ctx.createMediaStreamSource(s.media);
    const node = (s.node = this.env.workletNode(ctx));
    node.port.onmessage = (e) => this.frame(s, e.data);
    s.src.connect(node);
    node.connect(ctx.destination);
    if (ctx.state === "suspended") await ctx.resume();
  }

  private micGone(s: Session): void {
    if (this.s !== s || (s.phase !== "starting" && s.phase !== "recording")) return;
    s.gone = true;
    if (s.phase === "starting") return this.fail(s, "Your text is unchanged.");
    s.hint = MIC_GONE;
    this.stop();
  }

  private unplug(s: Session): void {
    if (s.node) {
      try {
        s.node.port.onmessage = null;
        s.node.disconnect();
      } catch {
        /* already gone */
      }
      s.node = null;
    }
    if (s.src) {
      try {
        s.src.disconnect();
      } catch {
        /* already gone */
      }
      s.src = null;
    }
    if (s.media) {
      for (const t of s.media.getTracks()) {
        t.onended = null;
        try {
          t.stop();
        } catch {
          /* already stopped */
        }
      }
      s.media = null;
    }
    if (s.ctx) {
      try {
        s.ctx.close().catch(() => {});
      } catch {
        /* already closed */
      }
      s.ctx = null;
    }
  }

  private frame(s: Session, raw: unknown): void {
    if (this.s !== s || !raw || typeof raw !== "object" || s.captured) return;
    const m = raw as { type?: string; pcm?: Float32Array; rms?: number };
    if (m.type === "chunk" && m.pcm) {
      s.chunks.push(m.pcm);
      s.samples += m.pcm.length;
      if (s.mode === "stream") {
        s.queue.push(m.pcm);
        this.pump(s);
      }
    } else if (m.type === "level") {
      s.level = Math.min(100, Math.round(Math.sqrt(m.rms || 0) * 160));
      this.emit();
    } else if (m.type === "flushed" || m.type === "cap") {
      s.capped = m.type === "cap";
      this.captured(s);
    }
  }

  private tick(s: Session): void {
    if (this.s !== s || s.phase !== "recording") return;
    this.emit();
    s.tick = setTimeout(() => this.tick(s), TICK_MS);
  }

  private captured(s: Session): void {
    if (this.s !== s || s.captured) return;
    s.captured = true;
    clearTimeout(s.flushWait);
    this.unplug(s);
    s.phase = "finishing";
    if (s.capped) s.hint = "Stopped at the five-minute limit.";
    this.emit();
    if (s.lost) return this.lostFail(s);
    if (!s.samples) return this.end(s, "Nothing was recorded. Your text is unchanged.");
    if (s.mode === "stream") this.pump(s);
    else void this.once(s);
  }

  private async openStream(s: Session): Promise<void> {
    let ticket = "";
    try {
      ticket = (await this.env.voice.ticket()).ticket;
    } catch (e) {
      return this.streamLost(s, `Inspan could not open a voice stream (${errMessage(e)})`);
    }
    if (this.s !== s || s.lost || s.mode !== "stream") return;
    let ws: SocketLike;
    try {
      ws = s.ws = this.env.socket(this.env.wsUrl(ticket));
    } catch {
      return this.streamLost(s, "The browser could not open the voice stream");
    }
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      if (this.s === s) ws.send(JSON.stringify({ type: "start", options: s.options }));
    };
    ws.onmessage = (e) => this.streamMsg(s, e.data);
    ws.onclose = () => {
      if (!s.final) this.streamLost(s, s.ready ? "The voice connection closed" : "T3 Code did not open the voice stream");
    };
    this.watch(s);
  }

  private watch(s: Session): void {
    clearTimeout(s.watch);
    s.watch = setTimeout(() => this.streamLost(s, "Live transcription stopped responding"), WAIT_MS);
  }

  private streamMsg(s: Session, raw: unknown): void {
    if (this.s !== s || s.final || s.lost) return;
    let m: StreamMsg | null = null;
    try {
      m = typeof raw === "string" ? (JSON.parse(raw) as StreamMsg | null) : null;
    } catch {
      m = null;
    }
    if (!m || typeof m !== "object") return this.streamLost(s, "T3 Code sent an unreadable voice message");
    if (m.type === "ready") {
      s.ready = true;
      clearTimeout(s.watch);
      this.pump(s);
    } else if (m.type === "update") {
      s.inflight = Math.max(0, s.inflight - 1);
      const t = m.text && typeof m.text === "object" ? (m.text as { committed?: unknown; tentative?: unknown }) : null;
      if (t) {
        s.preview = { committed: String(t.committed ?? ""), tentative: String(t.tentative ?? "") };
        this.emit();
      }
      clearTimeout(s.watch);
      this.pump(s);
    } else if (m.type === "finished") {
      s.final = true;
      clearTimeout(s.watch);
      this.closeWs(s);
      void this.finalText(s, String(m.text ?? ""));
    } else if (m.type === "error") {
      this.streamLost(s, plain(String(m.message || "T3 Code stopped the voice stream")).replace(/\.$/, ""));
    }
  }

  private pump(s: Session): void {
    const ws = s.ws;
    if (!s.ready || !ws || ws.readyState !== 1 || s.finishSent || s.lost) return;
    while (s.inflight < WINDOW && s.queue.length) {
      ws.send(s.queue.shift()!);
      s.inflight++;
    }
    if (s.captured && !s.queue.length && !s.inflight) {
      s.finishSent = true;
      ws.send(JSON.stringify({ type: "finish" }));
    }
    if (s.inflight || s.finishSent) this.watch(s);
  }

  private closeWs(s: Session): void {
    const ws = s.ws;
    if (!ws) return;
    s.ws = null;
    ws.onopen = ws.onmessage = ws.onclose = null;
    try {
      ws.close();
    } catch {
      /* already closed */
    }
  }

  private streamLost(s: Session, why: string): void {
    if (this.s !== s || s.lost || s.final || s.mode !== "stream") return;
    clearTimeout(s.watch);
    this.closeWs(s);
    if (!s.ready) {
      s.mode = "once";
      s.queue = [];
      s.inflight = 0;
      if (s.captured) return void this.once(s);
      if (s.phase === "recording") s.hint = "Live text is unavailable, so this transcribes when you stop.";
      return this.emit();
    }
    s.lost = why;
    if (s.captured) return this.lostFail(s);
    s.hint = `${why}. Stopping the recording.`;
    this.stop();
  }

  private lostFail(s: Session): void {
    this.fail(s, `${s.lost}${s.samples ? ". Retry transcribes what you recorded." : "."} Your text is unchanged.`, true);
  }

  private async once(s: Session): Promise<void> {
    s.phase = "finishing";
    this.emit();
    let text = "";
    try {
      text = String((await this.env.voice.transcribe(pcmBody(s.options, s.chunks)))?.text ?? "");
    } catch (e) {
      if (this.s !== s) return;
      const data = isApiError(e) ? (e.data as { reason?: unknown } | null) : null;
      const busy = !!data && typeof data === "object" && data.reason === "speech_busy";
      return this.fail(s, `${busy ? "T3 Code is busy with another transcription. Retry in a moment." : `Transcription failed: ${errMessage(e).replace(/\.$/, "")}.`} Your text is unchanged.`, true);
    }
    if (this.s === s) await this.finalText(s, text);
  }

  private async finalText(s: Session, raw: string): Promise<void> {
    const heard = raw.trim();
    if (!heard) return this.end(s, "No speech was heard. Your text is unchanged.");
    let text = heard;
    let notice = "";
    if (this.clean) {
      s.phase = "cleaning";
      s.hint = s.gone ? MIC_GONE : "";
      this.emit();
      this.env.announce("Cleaning up the transcript.");
      const field = this.slots.get(s.slot)?.read() ?? { value: "", start: 0, end: 0 };
      const ctl = new AbortController();
      const skipped = new Promise<null>((r) => (s.skip = r));
      const body = {
        options: { speechCustomWords: s.words, speechPostProcessingPrompt: { mode: "default", customInstructions: "" } },
        transcript: heard,
        draft: draftContext(field),
      };
      try {
        const data = await Promise.race([this.env.voice.postProcess(body, ctl.signal), skipped]);
        if (data === null) ctl.abort();
        const t = String(data?.text ?? "").trim();
        if (t) text = t;
      } catch (e) {
        notice = `Cleanup failed (${errMessage(e).replace(/\.$/, "")}), so the transcript went in as heard.`;
      }
      s.skip = null;
      if (this.s !== s) return;
    }
    const slot = this.slots.get(s.slot);
    const f = slot?.read();
    if (slot && f) {
      const next = insertText(f, text);
      slot.write(next.value, next.caret);
    }
    const later = !!s.submitAfter && !this.moved(s);
    this.end(s, notice, "Inserted the transcript.");
    if (later) slot?.submit();
  }

  private moved(s: Session): boolean {
    const now = this.slots.get(s.slot)?.inst?.() ?? null;
    return !!s.inst && !!now && now !== s.inst;
  }

  private noteText(s: Session, text: string): string {
    return [s.gone ? MIC_GONE : "", text, this.moved(s) ? MOVED : ""].filter(Boolean).join(" ");
  }

  private release(s: Session): void {
    const slot = this.slots.get(s.slot);
    const a = this.env.activeElement();
    const refocus = !a || a.tagName === "BODY" || (!!slot && slot.holds(a));
    if (this.moved(s) && s.inst) this.held.set(s.slot, s.inst);
    clearTimeout(s.watch);
    clearTimeout(s.tick);
    clearTimeout(s.flushWait);
    this.unplug(s);
    this.closeWs(s);
    s.skip?.(null);
    this.s = null;
    this.emit();
    if (refocus) slot?.focus();
  }

  private end(s: Session, text: string, said?: string): void {
    if (this.s !== s) return;
    const note = this.noteText(s, text);
    if (note) this.setNote(s.slot, { tone: this.moved(s) ? "bad" : "note", text: note, retry: null }, true);
    this.release(s);
    this.env.announce([said, note].filter(Boolean).join(" "));
  }

  private fail(s: Session, msg: string, retry = false): void {
    if (this.s !== s) return;
    const text = this.noteText(s, msg);
    this.setNote(
      s.slot,
      { tone: "bad", text, retry: retry && s.samples ? { chunks: s.chunks, samples: s.samples, options: s.options, words: s.words, inst: s.inst } : null },
      true,
    );
    this.release(s);
    this.env.announce(text, true);
  }

  private note(id: string, text: string): void {
    this.setNote(id, { tone: "bad", text, retry: null });
  }

  private setNote(id: string, n: Note | null, quiet = false): void {
    if (n) this.notes = { ...this.notes, [id]: n };
    else if (this.notes[id]) {
      const { [id]: _, ...rest } = this.notes;
      this.notes = rest;
    } else return;
    if (n?.tone === "note") setTimeout(() => this.notes[id] === n && this.setNote(id, null), NOTE_MS);
    if (!quiet) this.emit();
  }

  private build(): DictSnapshot {
    const s = this.s;
    return {
      status: this.status,
      clean: this.clean,
      session: s ? { slot: s.slot, phase: s.phase, hint: s.hint, started: s.started, level: s.level, preview: s.preview } : null,
      notes: this.notes,
    };
  }

  private emit(): void {
    this.snap = this.build();
    for (const fn of [...this.listeners]) fn();
  }
}

export function browserEnv(voice: VoiceApi, rest: Pick<DictEnv, "words" | "storage" | "announce">): DictEnv {
  return {
    voice,
    ...rest,
    capReason() {
      if (typeof isSecureContext !== "undefined" && isSecureContext === false) return "browsers allow the microphone only over https:// or on this computer";
      const md = typeof navigator === "undefined" ? undefined : navigator.mediaDevices;
      if (!md || typeof md.getUserMedia !== "function") return "this browser cannot record from a microphone here";
      if (typeof AudioContext !== "function" || typeof AudioWorkletNode !== "function") return "this browser has no AudioWorklet";
      return "";
    },
    getUserMedia: (c) => navigator.mediaDevices.getUserMedia(c),
    audioContext: () => new AudioContext() as unknown as ContextLike,
    workletNode: (ctx) =>
      new AudioWorkletNode(ctx as unknown as AudioContext, "t3-pcm", {
        numberOfInputs: 1,
        numberOfOutputs: 1,
        outputChannelCount: [1],
        processorOptions: { maxSeconds: MAX_SECONDS },
      }) as unknown as NodeLike,
    socket: (url) => new WebSocket(url) as unknown as SocketLike,
    wsUrl: (ticket) => `${window.location.origin.replace(/^http/, "ws")}/api/voice/stream?ticket=${encodeURIComponent(ticket)}`,
    activeElement: () => document.activeElement,
    now: () => Date.now(),
  };
}
