import { useEffect, useId, useRef, useState, type RefObject } from "react";
import { isApiError } from "../api/errors";
import type { RestartView } from "../api/generated/RestartView";
import type { UpdateProgress } from "../api/generated/UpdateProgress";
import type { UpdateStage } from "../api/generated/UpdateStage";
import { readPageVersion } from "../api/version";
import { Exits, Layer } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { useOptionalComposer, type ComposerApi } from "../launch/ComposerProvider";
import { plain } from "../panes/markdown";
import { usePlan, type PlanApi } from "../panes/PlanWork";
import { useBoard, useBoardStore } from "../store/react";
import type { BoardStore } from "../store/store";
import type { PrefStorage } from "../theme/prefs";
import type { Dictation } from "../voice/dictation";
import { useOptionalDictation } from "../voice/Voice";
import { CopyButton, escapeCloses, useOutside } from "./popover";
import {
  callsLine,
  driftOf,
  forgetReloaded,
  installsItself,
  markReloaded,
  reloadedFor,
  runningCalls,
  sessionStore,
  unattendedResult,
  UPDATE_HIDDEN_KEY,
  UPDATE_SEEN_KEY,
  updateFinished,
  updateProgress,
  updateRefusal,
  updateView,
  type SessionStore,
  type UpdateOffer,
  type UpdateView,
} from "./service";

function readPref(storage: PrefStorage | null, key: string): string {
  try {
    return storage?.getItem(key) ?? "";
  } catch {
    return "";
  }
}

function savePref(storage: PrefStorage | null, key: string, value: string): void {
  try {
    storage?.setItem(key, value);
  } catch {
    return;
  }
}

function useFocusFirst(open: boolean, pop: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    if (open) pop.current?.querySelector<HTMLElement>("button, a[href]")?.focus();
  }, [open, pop]);
}

type Phase =
  | { kind: "offer" }
  | { kind: "confirm" }
  | { kind: "sending" }
  | { kind: "follow"; id: string | null; first: UpdateProgress | null; before: string[]; mine: boolean; lost?: boolean }
  | { kind: "manual" }
  | { kind: "error"; message: string; reload?: boolean };

export const UPDATE_POLL_MS = 2000;
export const AUTO_RELOAD_RETRY_MS = 2000;

const EDITING = "input, textarea, select, [contenteditable]";
const OPEN_DIALOG = 'dialog[open], [role="dialog"]:not([hidden])';
const RELOAD_SAFE = "[data-reload-safe]";
const TEXT_FIELD = ["textarea", ...["", "text", "search", "url", "email", "number", "tel", "password"].map((t) => (t ? `input[type="${t}"]` : "input:not([type])")), '[contenteditable]:not([contenteditable="false"])']
  .map((f) => `${f}:not([readonly]):not([disabled])`)
  .join(", ");

type Edits = Set<Element>;

interface Keepers {
  reload: () => void;
  composer: ComposerApi | null;
  dictation: Dictation | null;
  plan: PlanApi | null;
  edits: Edits;
}

function prune(edits: Edits): Edits {
  for (const f of edits) if (!f.isConnected) edits.delete(f);
  return edits;
}

function useEdits(): Edits {
  const [edits] = useState<Edits>(() => new Set());
  useEffect(() => {
    const typed = (e: Event) => {
      const f = e.target;
      if (f instanceof Element && f.matches(TEXT_FIELD) && !f.closest(RELOAD_SAFE)) prune(edits).add(f);
    };
    document.addEventListener("input", typed, true);
    return () => document.removeEventListener("input", typed, true);
  }, [edits]);
  return edits;
}

function unsavedWork(store: BoardStore, { composer, dictation, plan, edits }: Keepers): boolean {
  const leave = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(leave);
  if (leave.defaultPrevented) return true;
  const at = document.activeElement;
  if (at instanceof Element && at.closest(EDITING) && !at.closest(RELOAD_SAFE)) return true;
  if (document.querySelector(OPEN_DIALOG) || prune(edits).size > 0) return true;
  if (store.hasDrafts() || plan?.drafted) return true;
  if (dictation && Object.values(dictation.getSnapshot().notes).some((n) => n.retry !== null)) return true;
  return composer !== null && (composer.drafts.launch.trim() !== "" || composer.drafts.ask.trim() !== "");
}

function useAutoReload(target: string | null, session: SessionStore | null, store: BoardStore, keepers: Keepers): void {
  const latest = useRef(keepers);
  latest.current = keepers;
  useEffect(() => {
    if (!target || reloadedFor(session).includes(target)) return;
    const attempt = () => {
      if (unsavedWork(store, latest.current)) return false;
      if (markReloaded(session, target)) latest.current.reload();
      return true;
    };
    if (attempt()) return;
    const timer = setInterval(() => {
      if (attempt()) clearInterval(timer);
    }, AUTO_RELOAD_RETRY_MS);
    return () => clearInterval(timer);
  }, [target, session, store]);
}

function useRestart(store: BoardStore, pushed: RestartView | undefined, asking: boolean): RestartView | undefined {
  const [read, setRead] = useState<RestartView>();
  const reading = asking && pushed !== undefined;
  useEffect(() => {
    if (!reading) return;
    const gone = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = async () => {
      const next = await store.settings.updateRestart(gone.signal).catch(() => undefined);
      if (gone.signal.aborted) return;
      if (next) setRead((cur) => (cur?.calls === next.calls && cur.drainSecs === next.drainSecs ? cur : next));
      timer = setTimeout(() => void tick(), UPDATE_POLL_MS);
    };
    void tick();
    return () => {
      gone.abort();
      clearTimeout(timer);
      setRead(undefined);
    };
  }, [store, reading]);
  return read ?? pushed;
}

const reloadPage = () => window.location.reload();

const STEPS: readonly [UpdateStage, string][] = [
  ["started", "Start"],
  ["downloading", "Download and check"],
  ["waiting", "Wait for tool calls"],
  ["restarting", "Restart"],
  ["done", "Done"],
];

function stageLine(p: UpdateProgress, to: string, from: string, now: string | null, offline: boolean): string {
  switch (p.stage) {
    case "started":
      return `Starting the update to ${to}.`;
    case "downloading":
      return `Downloading ${to} and checking it.`;
    case "waiting":
      if (p.windowStart) return `Inspan ${to} will restart when idle during the selected window.`;
      return `Inspan ${to} is downloaded. It installs once no tool calls are running.`;
    case "restarting":
      return offline ? `Restarting the service on ${to}. Waiting for it to come back.` : `Restarting the service on ${to}.`;
    case "done":
      return p.error ? `Inspan now runs ${now || to}, but the workflow skills did not sync: ${plain(p.error)}` : `Inspan now runs ${now || to}.`;
    case "failed":
      return `The ${p.automatic ? "automatic update" : "update"} failed: ${plain(p.error ?? "no reason given")}. Inspan ${p.from || from} keeps running.`;
    case "cancelled":
      return `The update to ${to} was cancelled: ${plain(p.note ?? "no reason given")}.`;
  }
}

function automaticLine({ automatic, latest }: UpdateOffer): string | null {
  switch (automatic?.state) {
    case "ready":
      return "It installs by itself, and the service restarts.";
    case "waiting":
      return "It installs by itself once no tool calls are running, and the service restarts.";
    case "tried":
      return `Inspan already tried ${latest} once, so it won't install it by itself again. The next release still installs by itself.`;
    case "unavailable":
      return `Inspan can't install releases by itself here${automatic.reason ? `: ${automatic.reason}` : ""}.`;
    default:
      return null;
  }
}

function Steps({ stage, automatic }: Pick<UpdateProgress, "stage" | "automatic">) {
  const steps = STEPS.filter(([s]) => s !== "waiting" || automatic);
  const at = steps.findIndex(([s]) => s === stage);
  return (
    <ol className="upd-steps">
      {steps.map(([s, name], i) => {
        const state = i < at || stage === "done" ? "done" : i === at ? "now" : "todo";
        return (
          <li key={s} data-state={state} aria-current={state === "now" ? "step" : undefined}>
            {name}
          </li>
        );
      })}
    </ol>
  );
}

function refusedPhase(e: unknown, before: string[]): Phase {
  if (!isApiError(e)) return { kind: "error", message: e instanceof Error ? e.message : String(e) };
  if (e.kind === "network") return { kind: "follow", id: null, first: null, before, mine: true, lost: true };
  if (e.kind === "csrf") return { kind: "error", message: "the service restarted since this page loaded. Reload the page, then try again.", reload: true };
  const r = updateRefusal(e.status, e.data, e.message);
  if (r.kind === "manual") return { kind: "manual" };
  if (r.kind === "error") return { kind: "error", message: r.message };
  const running = r.progress && !updateFinished(r.progress) ? r.progress : null;
  return { kind: "follow", id: running?.id ?? null, first: running, before: r.progress ? [...before, r.progress.id] : before, mine: true };
}

export interface UpdateButtonProps {
  storage: PrefStorage | null;
  session?: SessionStore | null;
  reload?: () => void;
}

export function UpdateButton({ storage, session: sessionProp, reload = reloadPage }: UpdateButtonProps) {
  const store = useBoardStore();
  const composer = useOptionalComposer();
  const dictation = useOptionalDictation();
  const plan = usePlan();
  const edits = useEdits();
  const [session] = useState(() => (sessionProp === undefined ? sessionStore() : sessionProp));
  const service = useBoard((s) => s.board?.service);
  const auth = useBoard((s) => s.auth);
  const offline = useBoard((s) => s.connection !== "live");
  const running = typeof service?.version === "string" && service.version ? service.version : null;
  const [page, setPage] = useState<string | null>(() => readPageVersion());
  const [hidden, setHidden] = useState(() => readPref(storage, UPDATE_HIDDEN_KEY));
  const [seen, setSeen] = useState(() => readPref(storage, UPDATE_SEEN_KEY));
  const [open, setOpen] = useState(false);
  const [phase, setPhase] = useState<Phase>({ kind: "offer" });
  const [said, say] = useState("");
  const wrap = useRef<HTMLSpanElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const code = useRef<HTMLElement>(null);
  const announced = useRef("");
  const told = useRef("");
  const lastPanel = useRef("");
  const id = useId();

  useEffect(() => {
    if (page === null && running) setPage(running);
  }, [page, running]);

  const found = auth ? null : updateView(service?.update, running, page, hidden);
  const lastOffer = useRef<UpdateOffer | null>(null);
  if (found?.kind === "offer") lastOffer.current = found;

  const live = auth ? null : updateProgress(service?.update);
  const installsNext = found?.kind === "offer" && installsItself(found);
  const result = installsNext ? null : unattendedResult(live, running, seen);
  let followed: UpdateProgress | null = null;
  if (phase.kind === "follow") {
    const cur = phase.first;
    const fresh = (p: UpdateProgress) =>
      !phase.before.includes(p.id) && (!phase.mine || cur === null || updateFinished(cur) || Date.parse(p.at) > Date.parse(cur.at));
    const next = live && (live.id === phase.id || fresh(live)) ? live : null;
    if (next && (next.id !== cur?.id || next.stage !== cur.stage || next.at !== cur.at || next.error !== cur.error)) {
      const moved = next.id !== phase.id && phase.id !== null;
      setPhase({
        ...phase,
        id: next.id,
        first: next,
        before: moved && phase.id ? [...phase.before, phase.id] : phase.before,
        mine: phase.mine && !moved,
        lost: false,
      });
    }
    followed = next ?? cur;
  } else if (
    live &&
    ((phase.kind !== "confirm" && phase.kind !== "sending" && !updateFinished(live)) || (phase.kind === "offer" && result?.stage === "failed"))
  ) {
    setPhase({ kind: "follow", id: live.id, first: live, before: [], mine: false });
    followed = live;
  }
  const progress = followed;
  const busy = phase.kind === "follow" && progress === null;
  const inFlight = busy || (progress !== null && !updateFinished(progress));

  if (
    phase.kind === "follow" &&
    progress &&
    (progress.stage === "cancelled" ||
      (progress.stage === "done" && found?.kind === "offer") ||
      (progress.stage === "failed" && !phase.mine && progress.id !== result?.id && ((hidden !== "" && progress.to === hidden) || progress.automatic)))
  ) {
    setPhase({ kind: "offer" });
  }
  const keep =
    progress !== null &&
    phase.kind === "follow" &&
    progress.stage !== "done" &&
    progress.stage !== "cancelled" &&
    (phase.mine || !updateFinished(progress) || !hidden || progress.to !== hidden || progress.id === result?.id);
  const tracked: UpdateView | null =
    !auth && progress && keep
      ? {
          kind: "offer",
          current: progress.from || running || "",
          latest: progress.to ?? "",
          command: lastOffer.current?.command ?? "inspan update",
          notes: progress.notes ?? (lastOffer.current && lastOffer.current.latest === progress.to ? lastOffer.current.notes : null),
          automatic: null,
        }
      : null;
  const view = found ?? tracked;
  const offer = view?.kind === "offer" ? view : null;
  const installed = !view && result?.stage === "done" ? result : null;
  if (open && !offer && !installed) setOpen(false);
  const shown = open && (offer !== null || installed !== null);
  const latest = offer?.latest ?? "";
  const asking = phase.kind === "confirm" || phase.kind === "sending";
  const waiting = progress?.stage === "waiting" || (!asking && !progress && found?.kind === "offer" && found.automatic?.state === "waiting");
  const restart = useRestart(store, service?.restart, shown && (asking || waiting));
  const calls = asking ? callsLine(restart) : waiting ? runningCalls(restart) : null;

  const failed = progress?.stage === "failed";
  const to = progress?.to || latest || "the latest release";
  const line = progress ? stageLine(progress, to, offer?.current ?? "", running, offline) : "";
  const label = !view
    ? installed
      ? `Updated to ${installed.to}`
      : ""
    : view.kind === "reload"
      ? `Reload for ${view.version}`
      : waiting
        ? `Waiting to update to ${to}`
        : inFlight
          ? `Updating to ${to}`
          : failed
            ? `Update to ${to} failed`
            : `Update to ${view.latest || to}`;

  const current = running !== null && running === page;
  useEffect(() => {
    if (current) forgetReloaded(session);
  }, [current, session]);
  const updating = live !== null && !updateFinished(live) && live.stage !== "waiting";
  const reloadTarget = view?.kind === "reload" && !updating && !offline ? view.version : null;
  useAutoReload(reloadTarget, session, store, { reload, composer, dictation, plan, edits });
  const reloadedOnce = view?.kind === "reload" && reloadedFor(session).includes(view.version);

  const fresh =
    found?.kind === "offer"
      ? `Inspan ${found.latest} is available.${installsNext ? ` ${automaticLine(found)}` : ""}`
      : installed
        ? `Inspan updated itself to ${installed.to}.`
        : "";
  useEffect(() => {
    if (!fresh || announced.current === fresh) return;
    announced.current = fresh;
    say(fresh);
  }, [fresh]);

  const news = phase.kind === "manual" ? "This Inspan cannot update itself from the board." : phase.kind === "error" ? `The update did not start: ${phase.message}` : [line, failed && plain(progress?.nextStep ?? "")].filter(Boolean).join(" ");
  useEffect(() => {
    if (!news || told.current === news) return;
    told.current = news;
    say(news);
  }, [news]);

  useEffect(() => {
    if (!inFlight) return;
    const timer = setInterval(() => {
      const s = store.getState();
      if (s.connection !== "live" && s.retryAt !== null) store.reconnect();
    }, UPDATE_POLL_MS);
    return () => clearInterval(timer);
  }, [inFlight, store]);

  const panel = `${phase.kind}:${failed}`;
  useEffect(() => {
    if (lastPanel.current === panel) return;
    lastPanel.current = panel;
    if (shown) (pop.current?.querySelector<HTMLElement>("[data-focus]") ?? pop.current)?.focus();
  }, [panel, shown]);

  const dismiss = () => {
    setOpen(false);
    if (result && (installed || progress?.id === result.id)) {
      savePref(storage, UPDATE_SEEN_KEY, result.id);
      setSeen(result.id);
    }
    if (phase.kind === "confirm" || phase.kind === "manual" || phase.kind === "error" || busy || (progress && updateFinished(progress))) {
      setPhase({ kind: "offer" });
    }
  };

  useOutside(shown, wrap, dismiss);
  useFocusFirst(shown, pop);

  const close = (focus: boolean) => {
    dismiss();
    if (focus) btn.current?.focus();
  };

  const hide = () => {
    if (!offer) return;
    savePref(storage, UPDATE_HIDDEN_KEY, offer.latest);
    setHidden(offer.latest);
    setOpen(false);
    say(`Hidden until a release after ${offer.latest}.`);
  };

  const start = async () => {
    const before = live ? [live.id] : [];
    setPhase({ kind: "sending" });
    try {
      const started = await store.settings.startUpdate();
      setPhase({ kind: "follow", id: started.progress.id, first: started.progress, before, mine: true });
    } catch (e) {
      setPhase(isApiError(e) && e.kind === "auth" ? { kind: "offer" } : refusedPhase(e, before));
    }
  };

  const fallback = (lead: string) => (
    <>
      <p>{lead}</p>
      <code ref={code}>{offer?.command}</code>
      <div className="pop-row">
        <CopyButton text={offer?.command ?? ""} label="Copy command" source={code} />
        {offer?.notes ? (
          <a href={offer.notes} target="_blank" rel="noopener noreferrer">
            Release notes
          </a>
        ) : null}
      </div>
    </>
  );

  const notes = offer?.notes ? (
    <a href={offer.notes} target="_blank" rel="noopener noreferrer">
      Release notes
    </a>
  ) : null;

  const body = (o: UpdateOffer) => {
    if (phase.kind === "confirm" || phase.kind === "sending") {
      const sending = phase.kind === "sending";
      return (
        <>
          <h2>Update to {o.latest}?</h2>
          <p>Inspan restarts and the board reconnects by itself. Your agent threads keep running.</p>
          {calls ? <p>{calls}</p> : null}
          <div className="pop-row upd-acts">
            <button type="button" className="pbtn upd-go" data-focus="" aria-disabled={sending ? "true" : undefined} onClick={() => (sending ? undefined : void start())}>
              {sending ? "Starting…" : "Update and restart"}
            </button>
            <button type="button" className="pbtn" disabled={sending} onClick={() => setPhase({ kind: "offer" })}>
              Cancel
            </button>
            {notes}
          </div>
        </>
      );
    }
    if (phase.kind === "manual") {
      return fallback(`This Inspan cannot update itself from the board. Run this in a terminal instead:`);
    }
    if (phase.kind === "error") {
      return (
        <>
          <p className="upd-err" data-focus="" tabIndex={-1}>
            The update did not start: {phase.message}
          </p>
          {phase.reload ? (
            <button type="button" className="pbtn upd-go" onClick={() => window.location.reload()}>
              Reload the page
            </button>
          ) : null}
          {fallback("Run this in a terminal instead:")}
        </>
      );
    }
    if (failed && progress) {
      return (
        <>
          <p className="upd-err" data-focus="" tabIndex={-1}>
            {line}
          </p>
          {progress.nextStep ? (
            <>
              <p className="upd-next">{plain(progress.nextStep)}</p>
              {notes ? <div className="pop-row">{notes}</div> : null}
            </>
          ) : (
            fallback("Run this in a terminal instead:")
          )}
          {found ? (
            <button type="button" className="pbtn quiet" onClick={() => setPhase({ kind: "confirm" })}>
              Try again from the board
            </button>
          ) : null}
        </>
      );
    }
    if (progress) {
      return (
        <>
          <h2>
            {progress.automatic ? "Inspan is updating itself" : "Updating Inspan"} to {to}
          </h2>
          <Steps stage={progress.stage} automatic={progress.automatic || !!progress.windowStart} />
          <p className="upd-now" data-focus="" tabIndex={-1}>
            {line}
          </p>
          {waiting ? (
            <>
              {calls ? <p>{calls}</p> : null}
              {progress.windowStart ? <p>Cancel this update in Settings under Components &amp; updates.</p> : (
                <button type="button" className="pbtn upd-go" onClick={() => setPhase({ kind: "confirm" })}>
                  Update now
                </button>
              )}
            </>
          ) : null}
          {progress.note ? <p className="upd-note">{plain(progress.note)}</p> : null}
          {progress.stage === "done" ? null : <p className="upd-note">The board reconnects by itself once the service restarts.</p>}
          {notes ? <div className="pop-row">{notes}</div> : null}
        </>
      );
    }
    if (busy && phase.kind === "follow" && phase.lost) {
      return (
        <>
          <p className="upd-now" data-focus="" tabIndex={-1}>
            The board lost the service&apos;s reply, so it cannot tell whether the update started. If it did, its progress shows here.
          </p>
          {fallback("Otherwise, run this in a terminal:")}
          <button type="button" className="pbtn quiet" onClick={() => setPhase({ kind: "offer" })}>
            Back
          </button>
        </>
      );
    }
    if (busy) {
      return (
        <>
          <p className="upd-now" data-focus="" tabIndex={-1}>
            Another Inspan update is already running, perhaps in a terminal. The board reconnects by itself once the service restarts.
          </p>
          {notes ? <div className="pop-row">{notes}</div> : null}
          <button type="button" className="pbtn quiet" onClick={() => setPhase({ kind: "offer" })}>
            Back
          </button>
        </>
      );
    }
    return (
      <>
        <h2>Inspan {o.latest} is out</h2>
        <p className="upd-note">You run {o.current}</p>
        {automaticLine(o) ? <p>{automaticLine(o)}</p> : null}
        {calls ? <p>{calls}</p> : null}
        <div className="pop-row upd-acts">
          <button type="button" className="pbtn upd-go" data-focus="" onClick={() => setPhase({ kind: "confirm" })}>
            Update now
          </button>
          {notes}
        </div>
        <details className="upd-term">
          <summary>Update from a terminal</summary>
          <p>The board reconnects by itself once the service restarts.</p>
          <code ref={code}>{o.command}</code>
          <div className="pop-row">
            <CopyButton text={o.command} label="Copy command" source={code} />
          </div>
        </details>
        {installsItself(o) ? null : (
          <button type="button" className="pbtn quiet" onClick={hide}>
            Hide until the next release
          </button>
        )}
      </>
    );
  };

  const installedBody = (p: UpdateProgress) => (
    <>
      <h2>Inspan updated itself to {p.to}</h2>
      <p>
        It ran {p.from} before.{p.error ? ` The workflow skills did not sync: ${plain(p.error)}` : ""}
      </p>
      {p.note ? <p className="upd-note">{plain(p.note)}</p> : null}
      <div className="pop-row upd-acts">
        <button type="button" className="pbtn" onClick={() => close(true)}>
          Dismiss
        </button>
        {p.notes ? (
          <a href={p.notes} target="_blank" rel="noopener noreferrer">
            Release notes
          </a>
        ) : null}
      </div>
    </>
  );

  const popup = view?.kind !== "reload";
  const tip = () => {
    if (!view) return `Inspan updated itself to ${installed?.to ?? ""}.`;
    if (view.kind === "reload") {
      return reloadedOnce
        ? `Inspan now runs ${view.version}, but the board reloaded itself once and still got the page from ${page ?? "an older version"}. Reload to try again.`
        : `Inspan now runs ${view.version}; this page came from ${page ?? "an older version"}. Reload to get the new board.`;
    }
    if (inFlight) return line || `Inspan is updating to ${to}.`;
    if (failed) return line;
    return [`Inspan ${view.latest} is out; you run ${view.current}.`, automaticLine(view)].filter(Boolean).join(" ");
  };

  return (
    <span className="upd" ref={wrap} data-empty={view || installed ? undefined : ""}>
      <span className="sr" role="status">
        {said}
      </span>
      {view || installed ? (
        <button
          ref={btn}
          type="button"
          className={popup ? "hbtn" : "hbtn is-go"}
          aria-expanded={popup ? shown : undefined}
          aria-controls={popup ? id : undefined}
          aria-haspopup={popup ? "true" : undefined}
          aria-label={label}
          title={tip()}
          onClick={() => {
            if (view?.kind === "reload") return reload();
            if (shown) return close(true);
            setOpen(true);
            if (!inFlight && phase.kind !== "sending" && found?.kind === "offer") void store.settings.checkUpdate().catch(() => {});
          }}
        >
          <Icon name="update" />
          <span className="hl">{label}</span>
        </button>
      ) : null}
      <Exits>
        {shown && (offer || installed) ? (
          <Layer
            key="update"
            className="pop upd-pop"
            id={id}
            ref={pop}
            role="group"
            aria-label="inspan update"
            aria-busy={inFlight ? "true" : undefined}
            tabIndex={-1}
            onKeyDown={escapeCloses(() => close(true))}
          >
            {offer ? body(offer) : installed ? installedBody(installed) : null}
          </Layer>
        ) : null}
      </Exits>
    </span>
  );
}

function DriftFix({ cmd }: { cmd: string }) {
  const code = useRef<HTMLElement>(null);
  return (
    <div className="drift-fix">
      <code ref={code}>{cmd}</code>
      <CopyButton text={cmd} label="Copy" source={code} />
    </div>
  );
}

export function DriftButton() {
  const skills = useBoard((s) => s.board?.service?.skills);
  const auth = useBoard((s) => s.auth);
  const drift = auth ? null : driftOf(skills);
  const [open, setOpen] = useState(false);
  const [said, say] = useState("");
  const primed = useRef(false);
  const announced = useRef("");
  const wrap = useRef<HTMLSpanElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const id = useId();
  if (open && !drift) setOpen(false);
  const shown = open && drift !== null;
  const fix = drift ? drift.fixes.join(", then ") : "";
  const tip = drift ? `${drift.lines.join(" ")} Fix: ${fix}` : "";
  const label = drift?.label ?? "";
  const hasBoard = useBoard((s) => s.board !== null);

  useEffect(() => {
    if (!hasBoard) return;
    if (tip && tip !== announced.current) {
      announced.current = tip;
      if (primed.current) say(`${label}. ${tip}`);
    }
    primed.current = true;
  }, [hasBoard, tip, label]);

  useOutside(shown, wrap, () => setOpen(false));
  useFocusFirst(shown, pop);

  const close = (focus: boolean) => {
    setOpen(false);
    if (focus) btn.current?.focus();
  };

  return (
    <span className="upd" ref={wrap} data-empty={drift ? undefined : ""}>
      <span className="sr" role="status">
        {said}
      </span>
      {drift ? (
        <button
          ref={btn}
          type="button"
          className="hbtn drift-btn"
          aria-expanded={shown}
          aria-controls={id}
          aria-haspopup="true"
          aria-label={`${drift.label}. Fix: ${fix}`}
          title={tip}
          onClick={() => (shown ? close(true) : setOpen(true))}
        >
          <Icon name="warning" />
          <span className="hl">{drift.label}</span>
        </button>
      ) : null}
      <Exits>
        {shown && drift ? (
          <Layer key="drift" className="pop upd-pop drift-pop" id={id} ref={pop} role="group" aria-label="Inspan workflow skills" onKeyDown={escapeCloses(() => close(true))}>
            <h2>{drift.label}</h2>
            {drift.lines.map((line) => (
              <p key={line}>{line}</p>
            ))}
            <p>{drift.fixes.length === 1 ? "Run this to fix it:" : "Run these, in order:"}</p>
            {drift.fixes.map((cmd) => (
              <DriftFix key={cmd} cmd={cmd} />
            ))}
          </Layer>
        ) : null}
      </Exits>
    </span>
  );
}
