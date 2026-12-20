import { useEffect, useId, useRef, useState } from "react";
import type { TypesafeKeyStatus } from "../api/generated/TypesafeKeyStatus";
import { useBoardStore } from "../store/react";
import { keyLine, testHint, testLine, type KeyLine } from "./typesafeKey";
import "./models.css";

export interface TypesafeKeyProps {
  active: boolean;
  held: boolean;
  revision?: string | null;
  onSaving?: () => void;
  onSaved?: () => void | Promise<void>;
}

type Busy = "" | "load" | "save" | "remove" | "test";

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export function TypesafeKey({ active, held, revision = null, onSaving, onSaved }: TypesafeKeyProps) {
  const store = useBoardStore();
  const id = useId();
  const [status, setStatus] = useState<TypesafeKeyStatus | null>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState<Busy>("");
  const [confirming, setConfirming] = useState(false);
  const [msg, setMsg] = useState<KeyLine>({ text: "", tone: "" });
  const [loadErr, setLoadErr] = useState("");
  const [tested, setTested] = useState<KeyLine | null>(null);
  const keep = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!active) return;
    const ctl = new AbortController();
    setBusy("load");
    store.settings
      .typesafeKey(ctl.signal)
      .then((s) => {
        if (ctl.signal.aborted) return;
        setStatus(s);
        setLoadErr("");
      })
      .catch((e: unknown) => {
        if (!ctl.signal.aborted) setLoadErr("Could not read the key status: " + errText(e));
      })
      .finally(() => {
        if (!ctl.signal.aborted) setBusy("");
      });
    return () => ctl.abort();
  }, [active, revision, store]);

  useEffect(() => {
    if (confirming) keep.current?.focus();
  }, [confirming]);

  const editable = !!status?.editable;
  const writeOff = !status || !editable || held || busy !== "";
  const saveOff = writeOff || confirming || !key.trim();
  const removable = !!status && editable && status.source === "managed";
  const hint = status ? testHint(status) : "";
  const testOff = !status || busy !== "" || hint !== "";

  async function write(what: "save" | "remove") {
    if (what === "save" ? saveOff : writeOff) return;
    setBusy(what);
    setTested(null);
    onSaving?.();
    setMsg({ text: what === "save" ? "Saving the key..." : "Removing the key...", tone: "" });
    try {
      const next = what === "save" ? await store.settings.putTypesafeKey(key) : await store.settings.clearTypesafeKey();
      setStatus(next);
      setLoadErr("");
      setKey("");
      setMsg({ text: what === "save" ? "Key saved." : "Key removed.", tone: "good" });
    } catch (e) {
      setMsg({ text: errText(e), tone: "bad" });
    } finally {
      setBusy("");
      setConfirming(false);
      if (onSaved) await Promise.resolve().then(onSaved).catch(() => undefined);
    }
  }

  async function test() {
    if (testOff) return;
    setBusy("test");
    setTested({ text: "Testing the key...", tone: "" });
    try {
      setTested(testLine(await store.settings.testTypesafeKey()));
    } catch (e) {
      setTested({ text: errText(e), tone: "bad" });
    } finally {
      setBusy("");
    }
  }

  const line: KeyLine = status
    ? keyLine(status)
    : loadErr
      ? { text: loadErr, tone: "bad" }
      : { text: busy === "load" ? "Checking the key..." : "", tone: "" };
  const tone = (l: KeyLine) => (l.tone ? `md-msg ${l.tone}` : "md-msg");

  return (
    <section className="md-sec ts-key" aria-labelledby={`${id}-h`}>
      <div className="md-sec-h">
        <h3 tabIndex={-1} id={`${id}-h`}>API key</h3>
        <span className={line.tone === "bad" ? "md-cur bad" : "md-cur"} id="typesafe-key-state" role="status">
          {line.text}
        </span>
      </div>
      <p className="meta">
        Save the key separately. Inspan stores it in a private file referenced by <code className="mono">typesafe.apiKey</code> and never displays it again.
      </p>
      <p className="meta" id="typesafe-key-hold" hidden={!held || !editable}>
        Save or discard your other changes before you change the key.
      </p>
      <div className="md-field">
        <label htmlFor={`${id}-key`}>{status?.state === "notSet" ? "API key" : "New API key"}</label>
        <input
          id={`${id}-key`}
          className="ts-key-in"
          type="password"
          autoComplete="new-password"
          spellCheck={false}
          value={key}
          disabled={writeOff || confirming}
          onChange={(e) => setKey(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              void write("save");
            }
          }}
        />
      </div>
      <div className="md-acts" hidden={confirming}>
        <button className={saveOff ? "pbtn" : "pbtn go"} type="button" id="typesafe-key-save" disabled={saveOff} onClick={() => void write("save")}>
          {status?.state === "notSet" ? "Save key" : "Replace key"}
        </button>
        {removable ? (
          <button className="pbtn" type="button" id="typesafe-key-remove" disabled={writeOff} onClick={() => setConfirming(true)}>
            Remove key
          </button>
        ) : null}
        <button className="pbtn" type="button" id="typesafe-key-test" disabled={testOff} onClick={() => void test()}>
          Test key
        </button>
        <span className={tone(msg)} aria-live="polite">
          {msg.text}
        </span>
      </div>
      <div className="md-acts" role="group" aria-labelledby={`${id}-confirm`} hidden={!confirming}>
        <span id={`${id}-confirm`}>Remove the key? Inspan clears typesafe.apiKey and deletes its key file.</span>
        <button ref={keep} className="pbtn" type="button" id="typesafe-key-keep" onClick={() => setConfirming(false)}>
          Keep the key
        </button>
        <button className="pbtn" type="button" id="typesafe-key-drop" disabled={writeOff} onClick={() => void write("remove")}>
          Remove
        </button>
      </div>
      <p className="md-msg bad" id="typesafe-key-refresh" aria-live="polite">
        {status ? loadErr : ""}
      </p>
      {hint ? <p className="meta">{hint}</p> : null}
      {tested ? (
        <p className={tone(tested)} id="typesafe-key-tested" aria-live="polite">
          {tested.text}
        </p>
      ) : null}
    </section>
  );
}
