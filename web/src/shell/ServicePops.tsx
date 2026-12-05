import { useEffect, useId, useRef, useState, type RefObject } from "react";
import { readPageVersion } from "../api/version";
import { Icon } from "../layout/icons";
import { useBoard } from "../store/react";
import type { PrefStorage } from "../theme/prefs";
import { CopyButton, escapeCloses, useOutside } from "./popover";
import { driftOf, UPDATE_HIDDEN_KEY, updateView } from "./service";

function readHidden(storage: PrefStorage | null): string {
  try {
    return storage?.getItem(UPDATE_HIDDEN_KEY) ?? "";
  } catch {
    return "";
  }
}

function saveHidden(storage: PrefStorage | null, version: string): void {
  try {
    storage?.setItem(UPDATE_HIDDEN_KEY, version);
  } catch {
    return;
  }
}

function useFocusFirst(open: boolean, pop: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    if (open) pop.current?.querySelector<HTMLElement>("button, a[href]")?.focus();
  }, [open, pop]);
}

export function UpdateButton({ storage }: { storage: PrefStorage | null }) {
  const service = useBoard((s) => s.board?.service);
  const auth = useBoard((s) => s.auth);
  const running = typeof service?.version === "string" && service.version ? service.version : null;
  const [page, setPage] = useState<string | null>(() => readPageVersion());
  const [hidden, setHidden] = useState(() => readHidden(storage));
  const [open, setOpen] = useState(false);
  const [said, say] = useState("");
  const wrap = useRef<HTMLSpanElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const code = useRef<HTMLElement>(null);
  const announced = useRef("");
  const id = useId();

  useEffect(() => {
    if (page === null && running) setPage(running);
  }, [page, running]);

  const view = auth ? null : updateView(service?.update, running, page, hidden);
  const offer = view?.kind === "offer" ? view : null;
  if (open && !offer) setOpen(false);
  const shown = open && offer !== null;
  const latest = offer?.latest ?? "";
  const label = view ? (view.kind === "reload" ? `Reload for ${view.version}` : `Update to ${view.latest}`) : "";

  useEffect(() => {
    if (!latest || announced.current === latest) return;
    announced.current = latest;
    say(`Inspan ${latest} is available.`);
  }, [latest]);

  useOutside(shown, wrap, () => setOpen(false));
  useFocusFirst(shown, pop);

  const close = (focus: boolean) => {
    setOpen(false);
    if (focus) btn.current?.focus();
  };

  const hide = () => {
    if (!offer) return;
    saveHidden(storage, offer.latest);
    setHidden(offer.latest);
    setOpen(false);
    say(`Hidden until a release after ${offer.latest}.`);
  };

  return (
    <span className="upd" ref={wrap} data-empty={view ? undefined : ""}>
      <span className="sr" role="status">
        {said}
      </span>
      {view ? (
        <button
          ref={btn}
          type="button"
          className={view.kind === "reload" ? "hbtn is-go" : "hbtn"}
          aria-expanded={view.kind === "offer" ? shown : undefined}
          aria-controls={view.kind === "offer" ? id : undefined}
          aria-haspopup={view.kind === "offer" ? "true" : undefined}
          aria-label={label}
          title={
            view.kind === "reload"
              ? `Inspan now runs ${view.version}; this page came from ${page ?? "an older version"}. Reload to get the new board.`
              : `Inspan ${view.latest} is out; you run ${view.current}.`
          }
          onClick={() => (view.kind === "reload" ? window.location.reload() : shown ? close(true) : setOpen(true))}
        >
          <Icon name="update" />
          <span className="hl">{label}</span>
        </button>
      ) : null}
      {shown && offer ? (
        <div className="pop upd-pop" id={id} ref={pop} role="group" aria-label="inspan update" onKeyDown={escapeCloses(() => close(true))}>
          <p>
            Inspan {offer.latest} is out; you run {offer.current}. Run this in a terminal. The board reconnects by itself once the service restarts.
          </p>
          <code ref={code}>{offer.command}</code>
          <div className="pop-row">
            <CopyButton text={offer.command} label="Copy command" source={code} />
            {offer.notes ? (
              <a href={offer.notes} target="_blank" rel="noopener noreferrer">
                Release notes
              </a>
            ) : null}
          </div>
          <button type="button" className="pbtn quiet" onClick={hide}>
            Hide until the next release
          </button>
        </div>
      ) : null}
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
      {shown && drift ? (
        <div className="pop upd-pop drift-pop" id={id} ref={pop} role="group" aria-label="Inspan workflow skills" onKeyDown={escapeCloses(() => close(true))}>
          {drift.lines.map((line) => (
            <p key={line}>{line}</p>
          ))}
          <p>{drift.fixes.length === 1 ? "Run this to fix it:" : "Run these, in order:"}</p>
          {drift.fixes.map((cmd) => (
            <DriftFix key={cmd} cmd={cmd} />
          ))}
        </div>
      ) : null}
    </span>
  );
}
