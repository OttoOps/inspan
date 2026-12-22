import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { UnriddenModel } from "../api/generated/UnriddenModel";
import type { UnriddenStatus } from "../api/generated/UnriddenStatus";
import type { UnriddenWorker } from "../api/generated/UnriddenWorker";
import { useBoardStore } from "../store/react";
import {
  downloadLine,
  failureHint,
  flavorName,
  forQuant,
  installedAny,
  isDeviceRefusal,
  jobLine,
  memoryLine,
  modelName,
  percent,
  quantOption,
  refusalHint,
  refusedLine,
  removeLine,
  room,
  running,
  short,
  size,
  testLine,
  workerLine,
  type Line,
} from "./unridden";
import "./models.css";
import "./unridden.css";

export interface UnriddenProps {
  active: boolean;
  local: boolean;
  pollMs?: number;
}

type Busy = "" | "load" | "install" | "cancel" | "switch" | "remove" | "start" | "stop" | "unload" | "test";
type Confirm = { kind: "remove"; model: UnriddenModel } | { kind: "switch"; model: UnriddenModel } | { kind: "removeAll" } | null;

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

const installedQuantRuns = (m: UnriddenModel) => m.quants.find((q) => q.id === m.quant)?.runs ?? true;

const workerKey = (w: UnriddenWorker) => [w.state, w.pid, w.model, w.weights].join("|");

const tone = (l: Line) => (l.tone ? `md-msg ${l.tone}` : "md-msg");

export function Unridden({ active, local, pollMs = 1000 }: UnriddenProps) {
  const store = useBoardStore();
  const id = useId();
  const [status, setStatus] = useState<UnriddenStatus | null>(null);
  const [worker, setWorker] = useState<UnriddenWorker | null>(null);
  const [loadErr, setLoadErr] = useState("");
  const [busy, setBusy] = useState<Busy>("");
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [msg, setMsg] = useState<Line>({ text: "", tone: "" });
  const [tested, setTested] = useState<(Line & { by: string | null }) | null>(null);
  const [installRetry, setInstallRetry] = useState(0);
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [workerRetry, setWorkerRetry] = useState(0);
  const keep = useRef<HTMLButtonElement>(null);
  const alive = useRef(true);
  const seq = useRef(0);
  const applied = useRef(0);
  const reading = useRef<AbortController | null>(null);
  const statusReading = useRef<AbortController | null>(null);

  const apply = useCallback((mine: number, w: UnriddenWorker) => {
    if (mine < applied.current) return false;
    applied.current = mine;
    setWorker(w);
    return true;
  }, []);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const readWorker = useCallback(
    async (signal?: AbortSignal) => {
      const mine = ++seq.current;
      reading.current?.abort();
      const ctl = new AbortController();
      reading.current = ctl;
      signal?.addEventListener("abort", () => ctl.abort(), { once: true });
      try {
        const w = await store.settings.unriddenWorker(ctl.signal);
        if (!alive.current || ctl.signal.aborted || !apply(mine, w)) return;
        setLoadErr("");
      } catch (e) {
        if (!alive.current || ctl.signal.aborted) return;
        setLoadErr("Could not read the worker's state: " + errText(e));
        setWorkerRetry((n) => n + 1);
      }
    },
    [store, apply],
  );

  useEffect(() => {
    if (!active) return;
    const ctl = new AbortController();
    setBusy("load");
    const mine = ++seq.current;
    Promise.all([store.settings.unridden(ctl.signal), store.settings.unriddenWorker(ctl.signal)])
      .then(([s, w]) => {
        if (ctl.signal.aborted) return;
        setStatus(s);
        apply(mine, w);
        setLoadErr("");
      })
      .catch((e: unknown) => {
        if (!ctl.signal.aborted) setLoadErr("Could not read the Sidepull install: " + errText(e));
      })
      .finally(() => {
        if (!ctl.signal.aborted) setBusy("");
      });
    return () => ctl.abort();
  }, [active, store, apply]);

  const readStatus = useCallback(
    async (signal?: AbortSignal) => {
      statusReading.current?.abort();
      const ctl = new AbortController();
      statusReading.current = ctl;
      signal?.addEventListener("abort", () => ctl.abort(), { once: true });
      try {
        const s = await store.settings.unridden(ctl.signal);
        if (!alive.current || ctl.signal.aborted) return null;
        setStatus(s);
        setLoadErr("");
        return s;
      } catch (e) {
        if (!alive.current || ctl.signal.aborted) return null;
        setLoadErr("Could not read the Sidepull install: " + errText(e));
        setInstallRetry((n) => n + 1);
        return null;
      }
    },
    [store],
  );

  const job = status?.job ?? null;
  const installing = running(job);
  const starting = worker?.state === "starting";

  useEffect(() => {
    if (!active || !status || busy !== "") return;
    const ctl = new AbortController();
    const t = setTimeout(() => {
      void readStatus(ctl.signal).then((s) => {
        if (s && installing && !running(s.job)) void readWorker();
      });
    }, installing ? pollMs : pollMs * 5);
    return () => {
      clearTimeout(t);
      ctl.abort();
    };
  }, [active, installing, status, busy, installRetry, pollMs, readStatus, readWorker]);

  const anyModel = !!status?.models.some((m) => m.installed);

  useEffect(() => {
    if (!active || !anyModel) return;
    const ctl = new AbortController();
    const t = setTimeout(() => void readWorker(ctl.signal), starting ? pollMs : pollMs * 5);
    return () => {
      clearTimeout(t);
      ctl.abort();
    };
  }, [active, anyModel, starting, worker, workerRetry, pollMs, readWorker]);

  useEffect(() => {
    if (confirm) keep.current?.focus();
  }, [confirm]);

  async function act<T>(what: Busy, pending: string, run: () => Promise<T>, done: (v: T) => Line | null) {
    if (busy !== "") return;
    setBusy(what);
    setConfirm(null);
    setMsg({ text: pending, tone: "" });
    statusReading.current?.abort();
    try {
      const v = await run();
      if (!alive.current) return;
      setMsg(done(v) ?? { text: "", tone: "" });
    } catch (e) {
      if (!alive.current) return;
      setMsg(refusedLine(e, status?.folder ?? "the install folder"));
      void readStatus();
      void readWorker();
    } finally {
      if (alive.current) setBusy("");
    }
  }

  const statusThen = (line: (s: UnriddenStatus) => Line | null) => (s: UnriddenStatus) => {
    setStatus(s);
    void readWorker();
    return line(s);
  };

  function install(model: string, quant: string) {
    setTested(null);
    void act("install", `Starting the install of ${modelName(status, model)}...`, () => store.settings.installUnridden(model, quant), statusThen(() => null));
  }

  function cancel(id: string) {
    void act("cancel", "Cancelling the install...", () => store.settings.cancelUnridden(id), statusThen(() => null));
  }

  function workerAct(what: "start" | "stop" | "unload") {
    setTested(null);
    const pending = { start: "Starting the worker...", stop: "Stopping the worker...", unload: "Unloading the model..." }[what];
    const mine = ++seq.current;
    void act(what, pending, () => store.settings.unriddenWorkerAct(what), (w) => {
      apply(mine, w);
      void readWorker();
      return null;
    });
  }

  function confirmed() {
    if (!confirm) return;
    setTested(null);
    if (confirm.kind === "switch") {
      const m = confirm.model;
      void act("switch", `Making ${m.name} the active model...`, () => store.settings.activateUnridden(m.id), statusThen(() => ({ text: `${m.name} is the active model.`, tone: "good" })));
    } else if (confirm.kind === "remove") {
      const m = confirm.model;
      void act("remove", `Removing ${m.name}...`, () => store.settings.removeUnriddenModel(m.id), statusThen(() => ({ text: `${m.name} was removed.`, tone: "good" })));
    } else {
      void act("remove", "Removing Sidepull...", () => store.settings.removeUnridden(), statusThen(() => ({ text: "Sidepull was removed. Other files in its folder were left alone.", tone: "good" })));
    }
  }

  async function test() {
    if (busy !== "") return;
    setBusy("test");
    setTested({ text: "Asking the local model a made-up test question...", tone: "", by: null });
    const mine = ++seq.current;
    try {
      const t = await store.settings.testUnridden();
      if (!alive.current) return;
      if (!apply(mine, t.worker)) void readWorker();
      setTested({ ...testLine(t), by: t.ok ? workerKey(t.worker) : null });
    } catch (e) {
      if (alive.current) setTested({ text: errText(e), tone: "bad", by: null });
    } finally {
      if (alive.current) setBusy("");
    }
  }

  if (!status) {
    if (!local) return null;
    const line: Line = loadErr ? { text: loadErr, tone: "bad" } : { text: "Checking this machine...", tone: "" };
    return (
      <section className="md-sec ud" aria-labelledby={`${id}-h`}>
        <div className="md-sec-h">
          <h3 tabIndex={-1} id={`${id}-h`}>Local model (Sidepull)</h3>
          <span className={line.tone === "bad" ? "md-cur bad" : "md-cur"} id="unridden-state" role="status">
            {line.text}
          </span>
        </div>
      </section>
    );
  }

  const any = installedAny(status) || status.removable;
  if (!local && !any && !installing) return null;

  const off = busy !== "" || !!confirm;
  const deviceRefused = isDeviceRefusal(status.refused);
  const startBlocked = deviceRefused || status.models.some((m) => m.active && !installedQuantRuns(m));
  const headline: Line = !status.supported
    ? { text: deviceRefused ? "Check the Sidepull device setting." : "This machine can't run a local model.", tone: "bad" }
    : installing
      ? { text: `Installing ${modelName(status, job.model)}.`, tone: "" }
      : !status.models.some((m) => m.installed)
        ? { text: "No model installed.", tone: "" }
        : worker
          ? workerLine(worker, status)
          : { text: "", tone: "" };
  const runtime = status.runtime
    ? `Sidepull ${status.runtime.version}, ${flavorName(status.runtime.flavor)} worker, is installed.`
    : status.supported
      ? `Not installed yet. The first install also fetches Sidepull ${status.version}${status.flavor ? ` with its ${flavorName(status.flavor)} worker` : ""}.`
      : "Not installed.";
  const w = worker?.state;
  const shownJob = job && !(job.stage === "done" && !status.models.some((m) => m.id === job.model && m.installed)) ? job : null;
  const shownTest = tested && (tested.by === null || (worker && tested.by === workerKey(worker))) ? tested : null;

  return (
    <section className="md-sec ud" aria-labelledby={`${id}-h`}>
      <div className="md-sec-h">
        <h3 tabIndex={-1} id={`${id}-h`}>Local model (Sidepull)</h3>
        <span className={headline.tone === "bad" ? "md-cur bad" : headline.tone === "good" ? "md-cur good" : "md-cur"} id="unridden-state" role="status">
          {headline.text}
        </span>
      </div>
      <p className="meta" id="unridden-machine">
        Installs on and runs on <strong>{status.machine || "this machine"}</strong> ({status.platform}), the machine this board&apos;s inspan runs on, in{" "}
        <code className="mono">{status.folder}</code>
        {status.free !== null ? `, which has ${size(status.free)} free` : ""}. Local never sends a question or the TypeSafe key to TypeSafe, and never falls back to Hosted. Once a model is installed it works offline.
      </p>
      {status.refused ? (
        <div className="ud-refused" id="unridden-refused">
          <p className="md-msg bad">{status.refused}</p>
          <p className="meta">{refusalHint(status.refused)}</p>
        </div>
      ) : null}
      <p className="meta" id="unridden-runtime">
        Runtime: {runtime}
      </p>
      {shownJob ? (
        <div className="ud-job" id="unridden-job">
          <p className={tone(jobLine(status, shownJob))} aria-live="polite">
            {jobLine(status, shownJob).text}
          </p>
          {installing ? (
            <progress className="ud-bar" max={100} value={percent(shownJob)} aria-label={`Install progress for ${modelName(status, shownJob.model)}`} />
          ) : null}
          {shownJob.stage === "failed" ? <p className="meta">{failureHint(shownJob.error)}</p> : null}
          <div className="md-acts">
            {installing ? (
              <button className="pbtn" type="button" id="unridden-cancel" disabled={busy !== ""} onClick={() => cancel(shownJob.id)}>
                Cancel
              </button>
            ) : null}
            {shownJob.stage === "failed" || shownJob.stage === "cancelled" ? (
              <button className="pbtn go" type="button" id="unridden-retry" disabled={off || !status.supported} onClick={() => install(shownJob.model, shownJob.quant)}>
                Retry
              </button>
            ) : null}
          </div>
        </div>
      ) : null}
      <ul className="ud-cards" aria-label="Local models">
        {status.models.map((m) => {
          const pick = picked[m.id] ?? m.quant;
          const v = forQuant(m, pick);
          const several = m.quants.length > 1;
          const pickName = m.quants.find((q) => q.id === pick)?.name ?? pick;
          const swap = m.installed && pick !== m.quant;
          const runs = installedQuantRuns(m);
          const repair = m.installed && !swap && status.buildsRuntime && status.supported;
          return (
            <li key={m.id} className="ud-card" aria-labelledby={`${id}-${m.id}`} data-model={m.id}>
              <div className="ud-card-h">
                <h4 id={`${id}-${m.id}`}>{m.name}</h4>
                {m.active ? <span className="ud-tag on">Active</span> : m.installed ? <span className="ud-tag">Installed</span> : null}
              </div>
              <dl className="ud-facts">
                {several ? (
                  <>
                    <dt>
                      <label htmlFor={`${id}-${m.id}-quant`}>Quantization</label>
                    </dt>
                    <dd>
                      <select id={`${id}-${m.id}-quant`} value={pick} disabled={off || installing} onChange={(e) => setPicked((p) => ({ ...p, [m.id]: e.target.value }))}>
                        {m.quants.map((q) => (
                          <option key={q.id} value={q.id}>
                            {quantOption(m, q)}
                          </option>
                        ))}
                      </select>
                    </dd>
                  </>
                ) : null}
                <dt>Download</dt>
                <dd>{downloadLine(v)}</dd>
                {v.shards.length ? (
                  <>
                    <dt>Files</dt>
                    <dd>
                      <code className="mono">{[v.file, ...v.shards].join(", ")}</code>
                    </dd>
                  </>
                ) : null}
                <dt>Disk needed</dt>
                <dd className={short(v, status.free) ? "bad" : undefined}>{room(v, status.free)}</dd>
                <dt>Hardware</dt>
                <dd>{m.hardware}</dd>
                {memoryLine(v, status.memory, status.platform) ? (
                  <>
                    <dt>Memory</dt>
                    <dd className={v.refused ? "bad" : undefined}>{memoryLine(v, status.memory, status.platform)}</dd>
                  </>
                ) : null}
                <dt>License</dt>
                <dd>{v.license}</dd>
                <dt>Source</dt>
                <dd>
                  <code className="mono">{v.source}</code>
                </dd>
              </dl>
              {v.downloads.length ? (
                <details className="ud-fetch">
                  <summary>Pinned files to download ({v.downloads.length})</summary>
                  <ul>
                    {v.downloads.map((d) => (
                      <li key={d.id}>
                        {d.id}, {size(d.size)}, {d.license}: <code className="mono">{d.url}</code>
                      </li>
                    ))}
                  </ul>
                  <p>Files already downloaded are left out, and an interrupted install can also reuse a whole partial download or model file it finds, so it may fetch less. Inspan checks each file against its sha256 before use: a download that doesn&apos;t match is deleted and the install fails, and Retry fetches it again. An install replaces a model file inspan didn&apos;t write only when that file already matches its sha256; otherwise it stops.</p>
                </details>
              ) : null}
              {status.supported && status.buildsRuntime && status.server === "python" ? (
                <p className="meta">Building the runtime also downloads CPython and the Python packages Sidepull&apos;s lock file pins, each checked against its hash.</p>
              ) : null}
              {swap ? <p className="meta">Installing {pickName} replaces the installed {m.quants.find((q) => q.id === m.quant)?.name ?? m.quant} once it is in place.</p> : null}
              <div className="md-acts">
                {!m.installed || swap ? (
                  <button
                    className="pbtn go"
                    type="button"
                    disabled={off || !status.supported || installing || short(v, status.free) || !!v.refused}
                    onClick={() => install(m.id, pick)}
                    aria-label={several ? `Download and install ${m.name} ${pickName}` : `Download and install ${m.name}`}
                  >
                    Download and install
                  </button>
                ) : null}
                {repair ? (
                  <button className="pbtn go" type="button" disabled={off || installing || short(m, status.free) || !!m.refused} onClick={() => install(m.id, m.quant)} aria-label={`Repair the runtime for ${m.name}`}>
                    Repair runtime
                  </button>
                ) : null}
                {m.installed && !m.active ? (
                  <button className="pbtn" type="button" disabled={off || installing || !runs} onClick={() => setConfirm({ kind: "switch", model: m })} aria-label={`Make ${m.name} active`}>
                    Make active
                  </button>
                ) : null}
                {m.installed ? (
                  <button className="pbtn" type="button" disabled={off || installing} onClick={() => setConfirm({ kind: "remove", model: m })} aria-label={`Remove ${m.name}`}>
                    Remove
                  </button>
                ) : null}
              </div>
              {short(v, status.free) ? <p className="md-msg bad">Not enough free disk space. Free some up in {status.folder}, then reopen Settings.</p> : null}
              {v.refused && (!m.installed || swap || !runs || repair) ? <p className="md-msg bad">{v.refused}</p> : null}
              {repair && !runs && !v.refused ? (
                <p className="md-msg bad">The installed worker can&apos;t run {several ? `${m.name} ${pickName}` : m.name}. Repair runtime rebuilds it for this machine.</p>
              ) : null}
            </li>
          );
        })}
      </ul>
      {anyModel && worker ? (
        <div className="ud-worker" id="unridden-worker">
          <h4>Worker</h4>
          <p className={tone(workerLine(worker, status))} id="unridden-worker-state" aria-live="polite">
            {workerLine(worker, status).text}
          </p>
          <div className="md-acts">
            <button className="pbtn go" type="button" id="unridden-start" disabled={off || installing || startBlocked || w === "ready" || w === "starting"} onClick={() => workerAct("start")}>
              Start
            </button>
            <button className="pbtn" type="button" id="unridden-stop" disabled={off || w === "stopped"} onClick={() => workerAct("stop")}>
              Stop
            </button>
            <button className="pbtn" type="button" id="unridden-unload" disabled={off || !(w === "ready" || w === "starting")} onClick={() => workerAct("unload")}>
              Unload
            </button>
            <button className="pbtn" type="button" id="unridden-test" disabled={off || w !== "ready"} onClick={() => void test()}>
              Test
            </button>
          </div>
          {w !== "ready" && !startBlocked ? <p className="meta">Test asks the running model a made-up question. Start the worker and wait for it to be ready first.</p> : null}
          {shownTest ? (
            <p className={tone(shownTest)} id="unridden-tested" aria-live="polite">
              {shownTest.text}
            </p>
          ) : null}
        </div>
      ) : null}
      {any ? (
        <div className="md-acts">
          <button className="pbtn" type="button" id="unridden-remove-all" disabled={off || installing} onClick={() => setConfirm({ kind: "removeAll" })}>
            Remove Sidepull
          </button>
        </div>
      ) : null}
      {confirm ? (
        <div className="md-acts ud-confirm" role="group" aria-labelledby={`${id}-confirm`}>
          <span id={`${id}-confirm`}>
            {confirm.kind === "switch"
              ? `Make ${confirm.model.name} the active model? A running worker restarts on it, and loading can take minutes.`
              : confirm.kind === "remove"
                ? removeLine(confirm.model)
                : `Remove Sidepull? Inspan stops the worker and deletes what it manages in ${status.folder}: the runtime folders and everything in them, downloads finished or not, staging folders, its record, and each model file that is unchanged since inspan wrote it or matches its pinned sha256. In each run folder it made for the worker, there or in the system's temporary folder, it deletes the socket and the log, then the folder once empty. Other files stay.`}
          </span>
          <button ref={keep} className="pbtn" type="button" id="unridden-keep" onClick={() => setConfirm(null)}>
            Keep it
          </button>
          <button className="pbtn" type="button" id="unridden-confirm" onClick={confirmed}>
            {confirm.kind === "switch" ? "Switch" : "Remove"}
          </button>
        </div>
      ) : null}
      <p className={tone(msg)} id="unridden-msg" aria-live="polite">
        {msg.text}
      </p>
      {loadErr ? (
        <p className="md-msg bad" id="unridden-refresh" aria-live="polite">
          {loadErr}
        </p>
      ) : null}
    </section>
  );
}
