"use strict";

const OUT_RATE = 16000;
const CHUNK = 8000;
const TAPS = 63;
const RING = 256;
const LEVEL_SECONDS = 0.05;
const MAX_SECONDS = 300;

function lowPass(cutoff) {
  const mid = (TAPS - 1) / 2;
  const h = new Float32Array(TAPS);
  let sum = 0;
  for (let k = 0; k < TAPS; k++) {
    const x = k - mid;
    const sinc = x === 0 ? 2 * cutoff : Math.sin(2 * Math.PI * cutoff * x) / (Math.PI * x);
    const w = 0.42 - 0.5 * Math.cos((2 * Math.PI * k) / (TAPS - 1)) + 0.08 * Math.cos((4 * Math.PI * k) / (TAPS - 1));
    h[k] = sinc * w;
    sum += h[k];
  }
  for (let k = 0; k < TAPS; k++) h[k] /= sum;
  return h;
}

class PcmProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const o = (options && options.processorOptions) || {};
    const seconds = Number(o.maxSeconds) > 0 ? Math.min(Number(o.maxSeconds), MAX_SECONDS) : MAX_SECONDS;
    this.step = sampleRate / OUT_RATE;
    this.kernel = lowPass((0.45 * Math.min(sampleRate, OUT_RATE)) / sampleRate);
    this.ring = new Float32Array(RING);
    this.seen = 0;
    this.next = TAPS - 1;
    this.out = new Float32Array(CHUNK);
    this.fill = 0;
    this.sent = 0;
    this.limit = Math.round(seconds * OUT_RATE);
    this.levelEvery = Math.max(1, Math.round(sampleRate * LEVEL_SECONDS));
    this.levelSum = 0;
    this.levelN = 0;
    this.done = false;
    this.port.onmessage = (e) => {
      if (e.data === "flush" && !this.done) this.finish("flushed");
    };
  }

  fir(at) {
    const h = this.kernel;
    const r = this.ring;
    let acc = 0;
    for (let k = 0; k < TAPS; k++) acc += h[k] * r[(at - k) & (RING - 1)];
    return acc;
  }

  emit() {
    if (!this.fill) return;
    const pcm = this.out.slice(0, this.fill);
    this.port.postMessage({ type: "chunk", pcm }, [pcm.buffer]);
    this.sent += this.fill;
    this.fill = 0;
  }

  finish(type) {
    this.emit();
    this.done = true;
    this.port.postMessage({ type });
  }

  push(sample) {
    this.ring[this.seen & (RING - 1)] = sample;
    this.levelSum += sample * sample;
    if (++this.levelN >= this.levelEvery) {
      this.port.postMessage({ type: "level", rms: Math.sqrt(this.levelSum / this.levelN) });
      this.levelSum = 0;
      this.levelN = 0;
    }
    this.seen++;
    while (this.next + 1 < this.seen) {
      const at = Math.floor(this.next);
      const frac = this.next - at;
      const a = this.fir(at);
      const v = a + frac * (this.fir(at + 1) - a);
      this.out[this.fill++] = v > 1 ? 1 : v < -1 ? -1 : v;
      this.next += this.step;
      if (this.fill === CHUNK) this.emit();
      if (this.sent + this.fill >= this.limit) return this.finish("cap");
    }
  }

  process(inputs) {
    if (this.done) return true;
    const input = inputs[0];
    if (!input || !input.length) return true;
    const channels = input.length;
    const frames = input[0].length;
    for (let i = 0; i < frames && !this.done; i++) {
      let s = 0;
      for (let c = 0; c < channels; c++) s += input[c][i];
      this.push(s / channels);
    }
    return true;
  }
}

registerProcessor("t3-pcm", PcmProcessor);
