import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { VoiceStatus } from "../api/generated/VoiceStatus";
import type { VoiceApi } from "../store/store";
import { Dictation, insertText, MIC_GONE, MOVED, pcmBody, WORKLET_URL, type ContextLike, type DictEnv, type FieldState, type SocketLike } from "./dictation";

class FakeSocket implements SocketLike {
  readyState = 0;
  binaryType = "";
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onclose: (() => void) | null = null;
  sent: unknown[] = [];
  closed = false;
  constructor(readonly url: string) {}
  send(d: unknown) {
    this.sent.push(d);
  }
  close() {
    this.closed = true;
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  msg(o: unknown) {
    this.onmessage?.({ data: JSON.stringify(o) });
  }
  json() {
    return this.sent.filter((d): d is string => typeof d === "string").map((d) => JSON.parse(d) as { type: string });
  }
  frames() {
    return this.sent.filter((d) => d instanceof Float32Array);
  }
}

const flush = async () => {
  for (let i = 0; i < 6; i++) await Promise.resolve();
};

function rig(opts: { status?: VoiceStatus; cap?: string; field?: string; caret?: number; inst?: () => string | null; voice?: Partial<VoiceApi>; gum?: () => Promise<never> } = {}) {
  const sockets: FakeSocket[] = [];
  const said: string[] = [];
  const port = { onmessage: null as ((e: { data: unknown }) => void) | null, posted: [] as unknown[], postMessage(m: unknown) { this.posted.push(m); } };
  const track = { onended: null as ((ev: Event) => void) | null, stop: vi.fn() };
  const ctx = {
    state: "suspended",
    destination: {},
    audioWorklet: { addModule: vi.fn(async () => {}) },
    createMediaStreamSource: vi.fn(() => ({ connect: vi.fn(), disconnect: vi.fn() })),
    resume: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
  };
  const voice: VoiceApi = {
    status: vi.fn(async () => opts.status ?? { available: true, supportsStreaming: true }),
    ticket: vi.fn(async () => ({ ticket: "t1" })),
    transcribe: vi.fn(async () => ({ text: "heard once" })),
    postProcess: vi.fn(async () => ({ text: "Cleaned text." })),
    ...opts.voice,
  };
  const stored = new Map<string, string>();
  const env: DictEnv = {
    voice,
    words: () => ["acme/widgets", "widgets", "Widgets", "x"],
    capReason: () => opts.cap ?? "",
    getUserMedia: opts.gum ?? vi.fn(async () => ({ getTracks: () => [track] })),
    audioContext: () => ctx as unknown as ContextLike,
    workletNode: () => ({ port, connect: vi.fn(), disconnect: vi.fn() }),
    socket: (url) => {
      const s = new FakeSocket(url);
      sockets.push(s);
      return s;
    },
    wsUrl: (t) => `ws://board/api/voice/stream?ticket=${t}`,
    storage: { getItem: (k) => stored.get(k) ?? null, setItem: (k, v) => void stored.set(k, v) },
    announce: (t) => said.push(t),
    activeElement: () => null,
    now: () => Date.now(),
  };
  const d = new Dictation(env);
  let field: FieldState = { value: opts.field ?? "", start: opts.caret ?? (opts.field ?? "").length, end: opts.caret ?? (opts.field ?? "").length };
  const submit = vi.fn();
  const focus = vi.fn();
  d.register("ask", {
    label: "Dictate",
    later: "Asks once the text is in.",
    read: () => field,
    write: (value, caret) => (field = { value, start: caret, end: caret }),
    submit,
    focus,
    holds: () => false,
    inst: opts.inst,
  });
  const emit = (data: unknown) => port.onmessage?.({ data });
  const unplugMic = () => track.onended?.(new Event("ended"));
  return { d, env, voice, sockets, said, port, track, ctx, emit, unplugMic, submit, focus, stored, field: () => field };
}

const pcm = (n: number) => new Float32Array(n).fill(0.25);

afterEach(() => vi.useRealTimers());

describe("Dictation", () => {
  it("streams PCM over the voice socket and inserts the cleaned transcript at the caret", async () => {
    const r = rig({ field: "Ask about  please", caret: 10 });
    await r.d.toggle("ask");
    expect(r.voice.status).toHaveBeenCalledOnce();
    expect(r.ctx.audioWorklet.addModule).toHaveBeenCalledWith(WORKLET_URL);
    expect(r.ctx.resume).toHaveBeenCalled();
    expect(r.d.getSnapshot().session).toMatchObject({ slot: "ask", phase: "recording" });
    await flush();
    const ws = r.sockets[0]!;
    expect(ws.url).toBe("ws://board/api/voice/stream?ticket=t1");
    expect(ws.binaryType).toBe("arraybuffer");
    ws.open();
    const start = ws.json()[0] as { type: string; options: { speechCustomWords: { term: string }[] } };
    expect(start.type).toBe("start");
    expect(start.options.speechCustomWords.map((w) => w.term)).toEqual(["acme/widgets", "widgets"]);

    r.emit({ type: "chunk", pcm: pcm(8) });
    r.emit({ type: "chunk", pcm: pcm(8) });
    r.emit({ type: "chunk", pcm: pcm(8) });
    expect(ws.frames()).toHaveLength(0);
    ws.msg({ type: "ready" });
    expect(ws.frames()).toHaveLength(2);
    ws.msg({ type: "update", text: { committed: "the ", tentative: "board" } });
    expect(ws.frames()).toHaveLength(3);
    expect(r.d.getSnapshot().session?.preview).toEqual({ committed: "the ", tentative: "board" });
    r.emit({ type: "level", rms: 0.25 });
    expect(r.d.getSnapshot().session?.level).toBe(80);

    r.d.stop();
    expect(r.port.posted).toEqual(["flush"]);
    r.emit({ type: "flushed" });
    expect(r.track.stop).toHaveBeenCalled();
    expect(r.ctx.close).toHaveBeenCalled();
    expect(ws.json().some((m) => m.type === "finish")).toBe(false);
    ws.msg({ type: "update", text: { committed: "the board", tentative: "" } });
    ws.msg({ type: "update", text: { committed: "the board", tentative: "" } });
    expect(ws.json().at(-1)).toEqual({ type: "finish" });
    ws.msg({ type: "finished", text: " the board " });
    await flush();
    expect(r.voice.postProcess).toHaveBeenCalledWith(
      expect.objectContaining({ transcript: "the board", draft: { text: "Ask about  please", selection: { start: 10, end: 10 } } }),
      expect.any(AbortSignal),
    );
    expect(r.field()).toEqual({ value: "Ask about Cleaned text. please", start: 23, end: 23 });
    expect(r.d.getSnapshot().session).toBeNull();
    expect(ws.closed).toBe(true);
    expect(r.said).toContain("Inserted the transcript.");
  });

  it("transcribes once when T3 Code has no streaming, as heard when cleanup is off", async () => {
    const r = rig({ status: { available: true } });
    r.d.setClean(false);
    expect(r.stored.get("t3board.dictation.cleanup")).toBe("off");
    await r.d.toggle("ask");
    expect(r.sockets).toHaveLength(0);
    r.emit({ type: "chunk", pcm: pcm(4) });
    r.d.stop();
    r.emit({ type: "flushed" });
    await flush();
    const body = vi.mocked(r.voice.transcribe).mock.calls[0]![0];
    const n = new DataView(body.buffer).getUint32(0, true);
    expect(JSON.parse(new TextDecoder().decode(body.slice(4, 4 + n)))).toMatchObject({ speechLanguage: "auto" });
    expect(body.byteLength).toBe(4 + n + 16);
    expect(r.voice.postProcess).not.toHaveBeenCalled();
    expect(r.field().value).toBe("heard once");
  });

  it("falls back to one transcription when the stream never opens", async () => {
    const r = rig();
    await r.d.toggle("ask");
    await flush();
    r.sockets[0]!.onclose?.();
    expect(r.d.getSnapshot().session?.hint).toBe("Live text is unavailable, so this transcribes when you stop.");
    r.emit({ type: "chunk", pcm: pcm(4) });
    r.d.stop();
    r.emit({ type: "flushed" });
    await flush();
    expect(r.voice.transcribe).toHaveBeenCalledOnce();
    expect(r.field().value).toBe("Cleaned text.");
  });

  it("stops and offers a retry when a ready stream is lost", async () => {
    const r = rig({ voice: { transcribe: vi.fn().mockRejectedValueOnce(new ApiError("http", "busy", 503, { reason: "speech_busy" })).mockResolvedValueOnce({ text: "again" }) } });
    await r.d.toggle("ask");
    await flush();
    const ws = r.sockets[0]!;
    ws.open();
    ws.msg({ type: "ready" });
    r.emit({ type: "chunk", pcm: pcm(4) });
    ws.msg({ type: "error", message: "Model crashed." });
    expect(r.port.posted).toEqual(["flush"]);
    r.emit({ type: "flushed" });
    expect(r.d.getSnapshot().notes.ask).toMatchObject({ tone: "bad", text: "Model crashed. Retry transcribes what you recorded. Your text is unchanged." });
    r.d.retry("ask");
    await flush();
    expect(r.d.getSnapshot().notes.ask?.text).toBe("T3 Code is busy with another transcription. Retry in a moment. Your text is unchanged.");
    r.d.retry("ask");
    await flush();
    expect(r.field().value).toBe("Cleaned text.");
  });

  it("says why when voice is unavailable, and never opens the microphone", async () => {
    const r = rig({ status: { available: false, reason: "T3 Code is not running" } });
    await r.d.toggle("ask");
    expect(r.env.getUserMedia).not.toHaveBeenCalled();
    expect(r.d.getSnapshot().notes.ask?.text).toBe("Dictation is unavailable: T3 Code is not running.");
    expect(r.d.why("ask")).toBe("T3 Code is not running");
    const missing = rig({ status: { available: true, state: "missing-model" } });
    await missing.d.probe();
    expect(missing.d.why("ask")).toBe("no speech model is installed; add one in T3 Code under Settings, Voice");
  });

  it("maps status failures and browser limits to reasons", async () => {
    const http = rig({ voice: { status: vi.fn(async () => Promise.reject(new ApiError("http", "x", 502, null))) } });
    expect(await http.d.probe()).toEqual({ available: false, reason: "Inspan answered 502 for the voice status" });
    const net = rig({ voice: { status: vi.fn(async () => Promise.reject(new ApiError("network", "x", 0, null))) } });
    expect(await net.d.probe()).toEqual({ available: false, reason: "Inspan could not be reached" });
    const cap = rig({ cap: "this browser has no AudioWorklet" });
    await cap.d.toggle("ask");
    expect(cap.voice.status).not.toHaveBeenCalled();
    expect(cap.d.getSnapshot().notes.ask?.text).toBe("Dictation is unavailable: this browser has no AudioWorklet.");
  });

  it("explains a blocked microphone", async () => {
    const r = rig({ gum: () => Promise.reject(Object.assign(new Error("denied"), { name: "NotAllowedError" })) });
    await r.d.toggle("ask");
    expect(r.d.getSnapshot().notes.ask?.text).toBe("The microphone is blocked. Allow it for this page in the browser's site settings, then try again.");
    expect(r.d.getSnapshot().session).toBeNull();
  });

  it("inserts the transcript as heard when cleanup fails or is skipped", async () => {
    const fail = rig({ status: { available: true }, voice: { postProcess: vi.fn(async () => Promise.reject(new Error("timed out."))) } });
    await fail.d.toggle("ask");
    fail.emit({ type: "chunk", pcm: pcm(2) });
    fail.d.stop();
    fail.emit({ type: "flushed" });
    await flush();
    expect(fail.field().value).toBe("heard once");
    expect(fail.d.getSnapshot().notes.ask?.text).toBe("Cleanup failed (timed out), so the transcript went in as heard.");

    let signal: AbortSignal | undefined;
    const skip = rig({ status: { available: true }, voice: { postProcess: vi.fn((_b: unknown, s?: AbortSignal) => ((signal = s), new Promise<never>(() => {}))) } });
    await skip.d.toggle("ask");
    skip.emit({ type: "chunk", pcm: pcm(2) });
    skip.d.stop();
    skip.emit({ type: "flushed" });
    await flush();
    expect(skip.d.getSnapshot().session?.phase).toBe("cleaning");
    skip.d.skip();
    await flush();
    expect(skip.field().value).toBe("heard once");
    expect(signal?.aborted).toBe(true);
  });

  it("submits once the text is in, unless the card moved", async () => {
    const r = rig({ status: { available: true } });
    await r.d.toggle("ask");
    r.emit({ type: "chunk", pcm: pcm(2) });
    expect(r.d.submitLater("ask")).toBe(true);
    expect(r.d.getSnapshot().session?.hint).toBe("Asks once the text is in.");
    r.emit({ type: "flushed" });
    await flush();
    expect(r.submit).toHaveBeenCalledOnce();

    let inst = "a";
    const m = rig({ status: { available: true }, inst: () => inst });
    await m.d.toggle("ask");
    m.emit({ type: "chunk", pcm: pcm(2) });
    m.d.submitLater("ask");
    inst = "b";
    m.emit({ type: "flushed" });
    await flush();
    expect(m.submit).not.toHaveBeenCalled();
    expect(m.d.getSnapshot().notes.ask).toMatchObject({ tone: "bad", text: MOVED });
  });

  it("cancels without touching the text, and notes an empty recording", async () => {
    const r = rig({ field: "keep" });
    await r.d.toggle("ask");
    r.d.cancel();
    expect(r.field().value).toBe("keep");
    expect(r.said).toContain("Dictation cancelled. Your text is unchanged.");
    expect(r.track.stop).toHaveBeenCalled();

    vi.useFakeTimers();
    const e = rig({ status: { available: true } });
    await e.d.toggle("ask");
    e.d.stop();
    await vi.advanceTimersByTimeAsync(1500);
    expect(e.d.getSnapshot().notes.ask).toMatchObject({ tone: "note", text: "Nothing was recorded. Your text is unchanged." });
    await vi.advanceTimersByTimeAsync(8000);
    expect(e.d.getSnapshot().notes.ask).toBeUndefined();
  });

  it("stops and transcribes what was captured when the microphone disconnects", async () => {
    const r = rig({ status: { available: true } });
    await r.d.toggle("ask");
    r.emit({ type: "chunk", pcm: pcm(4) });
    r.unplugMic();
    expect(r.d.getSnapshot().session).toMatchObject({ phase: "finishing", hint: MIC_GONE });
    expect(r.port.posted).toEqual(["flush"]);
    expect(r.said).toContain(`${MIC_GONE} Transcribing.`);
    r.emit({ type: "chunk", pcm: pcm(2) });
    r.emit({ type: "flushed" });
    expect(r.track.onended).toBeNull();
    expect(r.track.stop).toHaveBeenCalled();
    await flush();
    const body = vi.mocked(r.voice.transcribe).mock.calls[0]![0];
    expect(body.byteLength - 4 - new DataView(body.buffer).getUint32(0, true)).toBe(24);
    expect(r.field().value).toBe("Cleaned text.");
    expect(r.d.getSnapshot().notes.ask).toMatchObject({ tone: "note", text: MIC_GONE });
  });

  it("keeps the disconnect reason on screen through cleanup and a late stream close", async () => {
    const r = rig({ voice: { postProcess: vi.fn(() => new Promise<never>(() => {})) } });
    await r.d.toggle("ask");
    await flush();
    r.emit({ type: "chunk", pcm: pcm(4) });
    r.unplugMic();
    r.sockets[0]!.onclose?.();
    expect(r.d.getSnapshot().session?.hint).toBe(MIC_GONE);
    r.emit({ type: "flushed" });
    await flush();
    expect(r.d.getSnapshot().session).toMatchObject({ phase: "cleaning", hint: MIC_GONE });
    r.d.submitLater("ask");
    expect(r.d.getSnapshot().session?.hint).toBe(`${MIC_GONE} Asks once the text is in.`);
  });

  it("says why when the microphone disconnects before recording starts", async () => {
    const r = rig();
    let loaded = () => {};
    r.ctx.audioWorklet.addModule.mockImplementationOnce(() => new Promise<void>((done) => (loaded = done)));
    const started = r.d.toggle("ask");
    await flush();
    r.unplugMic();
    loaded();
    await started;
    expect(r.d.getSnapshot().session).toBeNull();
    expect(r.d.getSnapshot().notes.ask).toMatchObject({ tone: "bad", text: `${MIC_GONE} Your text is unchanged.` });
    expect(r.track.stop).toHaveBeenCalled();
    expect(r.sockets).toHaveLength(0);
  });

  it("ignores a track ending after a normal Stop", async () => {
    const r = rig({ status: { available: true } });
    await r.d.toggle("ask");
    expect(r.track.onended).toBeTypeOf("function");
    r.emit({ type: "chunk", pcm: pcm(4) });
    r.d.stop();
    r.unplugMic();
    expect(r.d.getSnapshot().session?.hint).toBe("");
    r.emit({ type: "flushed" });
    expect(r.track.onended).toBeNull();
    await flush();
    expect(r.field().value).toBe("Cleaned text.");
    expect(r.d.getSnapshot().notes.ask).toBeUndefined();
    expect(r.said.join(" ")).not.toContain(MIC_GONE);
  });

  it("refuses a second dictation while one runs", async () => {
    const r = rig();
    r.d.register("launch", { label: "L", read: () => null, write: () => {}, submit: () => {}, focus: () => {}, holds: () => false });
    await r.d.toggle("ask");
    expect(r.d.why("launch")).toBe("another dictation is running");
    await r.d.toggle("launch");
    expect(r.said).toContain("Finish the dictation in progress first.");
    r.d.stopIf((id) => id === "ask");
    expect(r.d.getSnapshot().session?.phase).toBe("finishing");
  });
});

describe("helpers", () => {
  it("frames options and PCM for one-shot transcription", () => {
    const body = pcmBody({ speechLanguage: "auto", speechTranslateToEnglish: false, speechCustomWords: [], speechRemoveFillerWords: true, speechSilenceFiltering: true }, [pcm(2), pcm(1)]);
    const n = new DataView(body.buffer).getUint32(0, true);
    expect(body.byteLength).toBe(4 + n + 12);
    expect(new Float32Array(body.slice(4 + n).buffer)[2]).toBe(0.25);
  });

  it("spaces inserted text against its neighbours", () => {
    expect(insertText({ value: "ab", start: 1, end: 1 }, "X")).toEqual({ value: "a X b", caret: 4 });
    expect(insertText({ value: "a.", start: 1, end: 1 }, "X")).toEqual({ value: "a X.", caret: 3 });
    expect(insertText({ value: "a ", start: 2, end: 2 }, ", X")).toEqual({ value: "a , X", caret: 5 });
  });
});
