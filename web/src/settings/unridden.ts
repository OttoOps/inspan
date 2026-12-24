import { isApiError } from "../api/errors";
import type { JobStage } from "../api/generated/JobStage";
import type { UnriddenJob } from "../api/generated/UnriddenJob";
import type { UnriddenModel } from "../api/generated/UnriddenModel";
import type { UnriddenQuant } from "../api/generated/UnriddenQuant";
import type { UnriddenStatus } from "../api/generated/UnriddenStatus";
import type { UnriddenTest } from "../api/generated/UnriddenTest";
import type { UnriddenWorker } from "../api/generated/UnriddenWorker";
import { plain } from "../panes/markdown";

export interface Line {
  text: string;
  tone: "" | "good" | "bad";
}

const STAGES: Record<JobStage, string> = {
  downloading: "Downloading",
  verifying: "Checking the download against its pinned sha256",
  unpacking: "Unpacking",
  installing: "Installing",
  done: "Installed",
  failed: "Failed",
  cancelled: "Cancelled",
};

export function sentence(t: string): string {
  return /[.!?]$/.test(t) ? t : `${t}.`;
}

export function size(bytes: number): string {
  if (bytes === 0) return "0 B";
  if (bytes >= 1e9) return `${(bytes / 1e9).toPrecision(3)} GB`;
  if (bytes >= 1e6) return `${Math.round(bytes / 1e6)} MB`;
  return `${Math.max(1, Math.round(bytes / 1e3))} KB`;
}

export function running(job: UnriddenJob | null): job is UnriddenJob {
  return !!job && !["done", "failed", "cancelled"].includes(job.stage);
}

export function modelName(s: UnriddenStatus | null, id: string | null): string {
  if (!id) return "the model";
  return s?.models.find((m) => m.id === id)?.name ?? id;
}

export function quantName(s: UnriddenStatus | null, model: string | null, quant: string): string | null {
  const m = s?.models.find((x) => x.id === model);
  if (!m || m.quants.length < 2) return null;
  return m.quants.find((q) => q.id === quant)?.name ?? quant;
}

export function forQuant(m: UnriddenModel, quant: string): UnriddenModel {
  const q = quant === m.quant ? undefined : m.quants.find((x) => x.id === quant);
  if (!q) return m;
  return { ...m, file: q.file, shards: q.shards, size: q.size, required: q.required, license: q.license, source: q.source, sha256: q.sha256, memory: q.memory, refused: q.refused, downloads: q.downloads, installed: q.installed };
}

export function quantOption(m: UnriddenModel, q: UnriddenQuant): string {
  const tags = [q.id === m.recommended ? "recommended here" : "", q.installed ? "installed" : "", q.refused ? "not for this machine" : ""].filter(Boolean);
  return tags.length ? `${q.name} (${tags.join(", ")})` : q.name;
}

export function installedAny(s: UnriddenStatus): boolean {
  return !!s.runtime || s.models.some((m) => m.installed);
}

export function percent(job: UnriddenJob): number {
  return job.total > 0 ? Math.min(100, Math.floor((job.done / job.total) * 100)) : 0;
}

export function jobLine(s: UnriddenStatus, job: UnriddenJob): Line {
  const quant = quantName(s, job.model, job.quant);
  const name = quant ? `${modelName(s, job.model)} ${quant}` : modelName(s, job.model);
  if (job.stage === "done") return { text: job.note ? `${plain(job.note)}.` : `${name} is installed.`, tone: "good" };
  if (job.stage === "cancelled") return { text: `Installing ${name} was cancelled. Nothing that already worked was changed.`, tone: "" };
  if (job.stage === "failed") return { text: sentence(`Installing ${name} failed: ${plain(job.error ?? "no reason given")}`), tone: "bad" };
  const what = job.artifact ? ` ${job.artifact}` : "";
  const bytes = job.total > 0 ? `, ${size(job.done)} of ${size(job.total)} (${percent(job)}%)` : "";
  return { text: `${STAGES[job.stage]}${what} for ${name}${bytes}.`, tone: "" };
}

export function failureHint(error: string | null): string {
  const e = error ?? "";
  if (/sha256/.test(e)) return "The file didn't match its pinned checksum and was deleted. Retry downloads it again; if it fails again, tell the inspan maintainers the pin may be out of date.";
  if (/could not download|downloading .* failed|stopped at|ended at|wrong offset/.test(e)) return "Check this machine's network connection, then Retry. A retry resumes the download where it stopped.";
  if (/disk|space/i.test(e)) return "Free up disk space in the install folder, then Retry.";
  return "Retry the install, or remove Sidepull and install again.";
}

export function isDeviceRefusal(refused: string | null): boolean {
  return refused?.includes("decisions.unridden.device") ?? false;
}

export function isServerRefusal(refused: string | null): boolean {
  return refused?.includes("decisions.unridden.server") ?? false;
}

export function unsupportedHeadline(refused: string | null): string {
  if (isServerRefusal(refused)) return "Check the Sidepull server setting.";
  if (isDeviceRefusal(refused)) return "Check the Sidepull device setting.";
  return "This machine can't run a local model.";
}

export function runtimeLine(s: UnriddenStatus): string {
  if (s.runtime) return `Sidepull ${s.runtime.version}, ${flavorName(s.runtime.flavor)} worker, is installed.`;
  const fetched = `Sidepull ${s.version}${s.flavor ? ` with its ${flavorName(s.flavor)} worker` : ""}`;
  if (!s.models.some((m) => m.installed)) return s.supported ? `Not installed yet. The first install also fetches ${fetched}.` : "Not installed.";
  const notReady = `Not ready for the ${s.server === "python" ? "Python" : "linked"} server.`;
  return s.supported ? `${notReady} Repair runtime fetches ${fetched} and keeps the installed models.` : notReady;
}

export function refusalHint(refused: string): string {
  if (isServerRefusal(refused)) return "Change the server in inspan's config file, then reopen Settings and install or repair the runtime. Installed models stay.";
  if (isDeviceRefusal(refused)) {
    const hint = 'Set decisions.unridden.device to "auto" or "cpu".';
    return refused.includes("nvidia-smi") ? `${hint} To select a specific GPU, use a supported index or UUID from nvidia-smi.` : hint;
  }
  if (/libgomp/.test(refused)) return "Install OpenMP with the system's package manager, then reopen Settings.";
  if (/glibc/.test(refused)) return "Run inspan on a newer Linux to use a local model, or pick Hosted or Off.";
  if (/Rosetta/.test(refused)) return "On an Apple Silicon Mac, install the Apple Silicon build of inspan. On an Intel Mac, pick Hosted or Off.";
  if (/needs macOS/.test(refused)) return "Update macOS in System Settings, or pick Hosted or Off.";
  return "Pick Hosted or Off, or run inspan on Linux x86-64 or an Apple Silicon Mac to use a local model.";
}

const GIB = 2 ** 30;

export function memoryLine(m: UnriddenModel, total: number | null, platform: string): string | null {
  if (m.memory === null) return null;
  const gib = Math.ceil(m.memory / GIB);
  const need =
    m.shards.length > 0 && !platform.startsWith("macos")
      ? `Leave about ${gib} GiB of host memory free for the shard files the worker keeps there`
      : `Leave about ${gib} GiB free while it runs at the default context`;
  return total === null ? `${need}.` : `${need}. This machine has ${Math.floor(total / GIB)} GiB.`;
}

export function flavorName(flavor: string): string {
  const names: Record<string, string> = { cpu: "CPU", cuda12: "CUDA 12", cuda13: "CUDA 13", metal: "Metal (Apple GPU)" };
  return names[flavor] ?? flavor;
}

export function refusedLine(e: unknown, folder: string): Line {
  const text = sentence(e instanceof Error ? e.message : String(e));
  if (!isApiError(e)) return { text, tone: "bad" };
  if (e.status === 507) return { text: `${text} Free up disk space in ${folder}, then try again.`, tone: "bad" };
  if (e.status === 422 && /libgomp/.test(text)) return { text: `${text} ${refusalHint(text)}`, tone: "bad" };
  return { text, tone: "bad" };
}

export function downloadLine(m: UnriddenModel): string {
  return m.shards.length ? `about ${size(m.size)} in ${m.shards.length + 1} files` : `about ${size(m.size)}`;
}

export function removeLine(m: UnriddenModel): string {
  const keep = "since inspan wrote it or still matches its sha256";
  if (!m.shards.length) return `Remove ${m.name}? Inspan stops the worker if it runs this model and deletes the ${size(m.size)} model file it recorded, as long as the file is unchanged ${keep}.`;
  return `Remove ${m.name}? Inspan stops the worker if it runs this model and deletes the ${m.shards.length + 1} model files it recorded, ${size(m.size)} in all, each as long as it is unchanged ${keep}. A file another installed model still uses stays.`;
}

export function room(m: UnriddenModel, free: number | null): string {
  if (m.installed && m.required === 0) return "None: it is installed.";
  if (free !== null && m.required > free) return `${size(m.required)}, and ${size(free)} is free.`;
  return size(m.required);
}

export function short(m: UnriddenModel, free: number | null): boolean {
  return free !== null && m.required > free;
}

export function workerLine(w: UnriddenWorker, s: UnriddenStatus | null): Line {
  const name = modelName(s, w.model);
  switch (w.state) {
    case "installed":
      if (s && isDeviceRefusal(s.refused)) return { text: "Installed, not running.", tone: "" };
      return { text: `Installed, not running. Start loads ${name}; so does the first board question.`, tone: "" };
    case "starting":
      return { text: `Starting: loading ${name}. This can take minutes.`, tone: "" };
    case "ready":
      return { text: `Ready, running ${name}${w.device ? ` on ${w.device}` : ""}.`, tone: "good" };
    case "unavailable":
      return { text: sentence(`Unavailable: ${plain(w.reason ?? "no reason given")}`), tone: "bad" };
    case "stopped":
      return { text: "Stopped. It stays stopped until you start it, and board questions fail as unavailable until then.", tone: "" };
  }
}

export function testLine(t: UnriddenTest): Line {
  const ms = t.latencyMs === null ? "" : ` in ${t.latencyMs} ms`;
  if (t.ok) return { text: `The local model answered the made-up test question${ms}. Nothing left this machine.`, tone: "good" };
  const why = plain(t.message ?? "the test failed");
  return { text: t.code ? `${why} (${t.code})` : why, tone: "bad" };
}
