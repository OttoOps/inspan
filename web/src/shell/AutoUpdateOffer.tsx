import { useId, useRef, useState } from "react";
import { isApiError } from "../api/errors";
import type { AutoUpdateOffer as Offer } from "../api/generated/AutoUpdateOffer";
import { inexact, isObj } from "../settings/conf";
import { useOptionalSettings } from "../settings/SettingsProvider";
import { useBoard, useBoardStore } from "../store/react";
import type { BoardStore } from "../store/store";

type Answer = "enable" | "dismiss";

interface Failure {
  text: string;
  reload: boolean;
}

const LATER = "You can turn on automatic updates later in Settings, under Runtime.";

async function enable(store: BoardStore): Promise<string | null> {
  const { file, revision, errors } = await store.settings.get();
  if (!isObj(file)) throw new Error(errors.map((e) => e.message).join(" ") || "Inspan could not read its settings file.");
  if (inexact(file)) throw new Error("A number in the settings file is too large for the browser to keep exactly. Turn on autoUpdate with inspan config edit.");
  if (file.updateCheck === false)
    throw new Error("They need update checks, which are off in the settings file. Turn on Check for updates in Settings, under Runtime, then try again.");
  const saved = await store.settings.save({ revision, file: { ...file, autoUpdate: true } });
  return saved.restart === null ? `Automatic updates are not running yet: ${saved.warnings.join(" ")}` : null;
}

function failureOf(answer: Answer, e: unknown): Failure {
  const kind = isApiError(e) ? e.kind : null;
  const message = e instanceof Error ? e.message : String(e);
  if (kind === "network") return { text: `${message} Try again.`, reload: false };
  const lead = answer === "enable" ? "Automatic updates are still off." : "Not dismissed.";
  if (kind === "csrf") return { text: `${lead} The service restarted since this page loaded. Reload the page, then try again.`, reload: true };
  return { text: `${lead} ${message}`, reload: false };
}

export function AutoUpdateOffer({ reload = () => window.location.reload() }: { reload?: () => void }) {
  const store = useBoardStore();
  const allowed = useOptionalSettings()?.access === "full";
  const pushed = useBoard((s) => s.board?.service?.autoUpdateOffer);
  const [busy, setBusy] = useState<Answer | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [warning, setWarning] = useState<string | null>(null);
  const [answered, setAnswered] = useState(false);
  const [said, say] = useState("");
  const strip = useRef<HTMLElement>(null);
  const held = useRef<Offer | undefined>(undefined);
  const title = useId();

  if (busy === null) held.current = pushed;
  const offer = answered ? undefined : held.current;

  const close = (done: string) => {
    if (strip.current?.contains(document.activeElement)) document.querySelector<HTMLElement>('.vtab[aria-selected="true"]')?.focus({ preventScroll: true });
    setAnswered(true);
    setWarning(null);
    say(done);
  };

  const answer = async (which: Answer) => {
    if (busy) return;
    setBusy(which);
    setFailure(null);
    try {
      if (which === "dismiss") {
        await store.settings.dismissUpdateOffer();
        close(`Dismissed. ${LATER}`);
      } else {
        const unapplied = await enable(store);
        if (unapplied) setWarning(unapplied);
        else close("Automatic updates are on.");
      }
    } catch (e) {
      setFailure(failureOf(which, e));
    } finally {
      setBusy(null);
    }
  };

  if (!allowed || (!offer && !warning && !said)) return null;
  return (
    <>
      <p className="sr" role="status">
        {said}
      </p>
      {warning ? (
        <section className="auto-offer" ref={strip} aria-label="Automatic updates">
          <p className="auto-offer-text upd-err" role="alert">
            {warning}
          </p>
          <div className="auto-offer-acts">
            <button type="button" className="pbtn" onClick={() => close("")}>
              Close
            </button>
          </div>
        </section>
      ) : offer ? (
        <section className="auto-offer" ref={strip} aria-labelledby={title}>
          <div className="auto-offer-text">
            <h2 id={title}>Keep Inspan up to date automatically?</h2>
            <p>Inspan waits for active tool calls to finish, then installs new releases and restarts. {LATER}</p>
            {offer.ghProblem ? <p>Automatic updates also need the GitHub CLI (gh) on the service&apos;s machine. Right now, {offer.ghProblem}.</p> : null}
            {failure ? (
              <p className="upd-err" role="alert">
                {failure.text}
              </p>
            ) : null}
          </div>
          <div className="auto-offer-acts">
            <button type="button" className="pbtn upd-go" aria-disabled={busy ? "true" : undefined} onClick={() => void answer("enable")}>
              {busy === "enable" ? "Enabling…" : "Enable auto-updates"}
            </button>
            <button type="button" className="pbtn" aria-disabled={busy ? "true" : undefined} onClick={() => void answer("dismiss")}>
              {busy === "dismiss" ? "Dismissing…" : "Dismiss"}
            </button>
            {failure?.reload ? (
              <button type="button" className="pbtn" onClick={reload}>
                Reload
              </button>
            ) : null}
          </div>
        </section>
      ) : null}
    </>
  );
}
