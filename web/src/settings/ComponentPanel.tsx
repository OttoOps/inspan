import { useCallback, useEffect, useRef, useState } from "react";
import type { DrawbarRequest } from "../api/board";
import type { DrawbarReview } from "../api/generated/DrawbarReview";
import type { Component } from "../api/generated/Component";
import type { Components } from "../api/generated/Components";
import { Icon } from "../layout/icons";
import { useBoardStore } from "../store/react";
import type { Section } from "./conf";
import "./components.css";

const names = { inspan: "Inspan", sidepull: "Sidepull", drawbar: "Drawbar" };
const captions = { inspan: "Board service", sidepull: "Local decisions", drawbar: "Git and build routing" };
const actions = { install: "Optional", current: "Up to date", paired: "Paired with Inspan", update: "Update available", blocked: "Needs attention", unavailable: "Not checked" };

function ComponentRow({ item, routes, children }: { item: Component; routes: string[]; children: React.ReactNode }) {
  const name = names[item.id];
  const title = item.error ? "Check failed" : actions[item.action];
  return (
    <li className="component-row">
      <header>
        <h4>{name}</h4>
        <span className="component-status" data-state={item.error ? "error" : item.action}>{title}</span>
      </header>
      <p className="meta">{captions[item.id]}</p>
      <dl>
        <div><dt>Installed</dt><dd>{item.installed ?? "Not detected"}</dd></div>
        {item.id !== "drawbar" && <div><dt>Running</dt><dd>{item.running ?? "Stopped"}</dd></div>}
        {item.required && <div><dt>Required</dt><dd>{item.required}</dd></div>}
        <div><dt>{item.error ? "Last seen" : "Published"}</dt><dd>
          {item.latest ? <a href={`https://github.com/OttoOps/${item.id}/releases/tag/v${item.latest}`} target="_blank" rel="noreferrer">{item.latest}</a> : "Unknown"}
        </dd></div>
      </dl>
      {item.id === "drawbar" && item.installed && <p className="meta">
        {routes.length > 0 ? `Routed through Drawbar on the service PATH · ${routes.join(", ")}` : "No Drawbar routes on the service PATH."}
      </p>}
      {item.reason && <p>{item.reason}</p>}
      {item.error && <p className="component-error">{item.error}</p>}
      {children}
      {item.checkedAt && <p className="meta">Last checked <time dateTime={item.checkedAt}>{new Date(item.checkedAt).toLocaleString()}</time></p>}
    </li>
  );
}

function DrawbarActions({ item, view, reload, disabled }: {
  item: Component;
  view: Components;
  reload: () => Promise<void>;
  disabled: boolean;
}) {
  const store = useBoardStore();
  const [plan, setPlan] = useState<DrawbarReview | null>(null);
  const [error, setError] = useState("");
  const [working, setWorking] = useState("");
  const reviewing = useRef<string | null>(null);
  const busy = disabled || !!working || view.drawbar.busy;
  const install = item.action === "install";
  const version = item.latest;
  const latestPlan = plan?.version === version ? plan : null;

  useEffect(() => () => {
    const id = reviewing.current;
    if (id) void store.settings.manageDrawbar({ operation: "cancel", id }).catch(() => {});
  }, [store, version]);

  async function manage(action: DrawbarRequest) {
    setError("");
    setWorking(action.operation === "preview" ? "Preparing a verified plan…" :
      action.operation === "cancel" ? "Discarding the plan…" :
      action.operation === "automatic" && !action.enabled ? "Turning off automatic updates…" :
      "Confirm on the host desktop. Drawbar will report the outcome here.");
    if (action.operation !== "preview") {
      setPlan(null);
      reviewing.current = null;
    }
    try {
      const review = await store.settings.manageDrawbar(action);
      if (review) {
        reviewing.current = review.id;
        setPlan(review);
      } else {
        await reload();
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      if (action.operation === "apply") await reload();
    } finally {
      setWorking("");
    }
  }

  return (
    <>
      {view.drawbar.result && <p>{view.drawbar.result}</p>}
      {(working || view.drawbar.busy) && <p role="status">{working || "Drawbar is busy. Check again when it finishes."}</p>}
      {error && <p role="alert" className="component-error">{error}</p>}
      {latestPlan && <div className="component-review">
        <strong>{install ? "Install" : "Update to"} Drawbar {latestPlan.version}</strong>
        <ul>{latestPlan.changes.map((change) => <li key={change}>{change}</li>)}</ul>
        <p>Approve these changes on <bdi>{view.machine}</bdi>. This review expires in ten minutes.</p>
        <div className="component-actions">
          <button type="button" className="pbtn" disabled={busy} onClick={() => void manage({ operation: "cancel", id: latestPlan.id })}>Cancel</button>
          <button type="button" className="pbtn primary" disabled={busy} onClick={() => void manage({ operation: "apply", id: latestPlan.id })}>Request host approval</button>
        </div>
      </div>}
      {!latestPlan && <div className="component-actions">
        {(install || item.action === "update") && version &&
          <button type="button" className="pbtn" disabled={busy} onClick={() => void manage({ operation: "preview", version })}>
            {install ? "Review Drawbar installation" : "Review Drawbar update"}
          </button>}
        {view.drawbar.capable && <button type="button" className="pbtn" disabled={busy}
          onClick={() => void manage({ operation: "automatic", enabled: !item.automatic })}>
          {item.automatic ? "Turn off automatic Drawbar updates" : "Allow automatic Drawbar updates…"}
        </button>}
      </div>}
      {view.drawbar.capable && <p className="meta">Automatic Drawbar updates are {item.automatic ? "on" : "off"}.
        {item.automatic ? " They run while release checks are on." : " Enabling them requires host approval."}</p>}
    </>
  );
}

export function ComponentPanel({ choose }: { choose: (section: Section) => void }) {
  const store = useBoardStore();
  const [view, setView] = useState<Components | null>(null);
  const [busy, setBusy] = useState(false);
  const [review, setReview] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState("");
  const pending = useRef<AbortController | null>(null);
  const load = useCallback(async (check: boolean) => {
    pending.current?.abort();
    const ctl = new AbortController();
    pending.current = ctl;
    setBusy(true);
    setProblem("");
    setReview(null);
    setNotice("");
    try {
      const data = await (check ? store.settings.checkComponents(ctl.signal) : store.settings.components(ctl.signal));
      if (!ctl.signal.aborted) {
        setView(data);
        if (check) setNotice(data.components.some((item) => item.error) ? "Some checks failed. See each component for details." : "Release checks complete.");
      }
    } catch (e) {
      if (!ctl.signal.aborted) setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      if (!ctl.signal.aborted) setBusy(false);
    }
  }, [store]);

  useEffect(() => {
    void load(false);
    return () => pending.current?.abort();
  }, [load]);

  async function install(version: string) {
    setBusy(true);
    setProblem("");
    setReview(null);
    try {
      const { progress } = await store.settings.updateInspan(version);
      setNotice(`Updating Inspan to ${progress.to}. Follow progress from the board's update menu.`);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="components" aria-busy={busy}>
      <div className="component-head">
        {view && <h3>On <bdi>{view.machine}</bdi> · <bdi>{view.user}</bdi></h3>}
        <button type="button" className="pbtn" disabled={busy || (view !== null && !view.checksEnabled)} onClick={() => void load(!!view)}>
          <Icon name="refresh" />{busy ? "Checking…" : view ? "Check all" : "Retry"}
        </button>
      </div>
      {problem && <p role="alert" className="component-error">{problem}</p>}
      {notice && <p role="status">{notice}</p>}
      {view && <>
        {!view.checksEnabled && <p>Release checks are off. Check the Runtime setting and the service environment.</p>}
        <ul>
          {view.components.map((item) => (
            <ComponentRow key={item.id} item={item} routes={view.routes}>
              {item.id === "inspan" && <>
                <div className="component-actions">
                  <button type="button" className="pbtn" onClick={() => choose("runtime")}>Automatic updates · {item.automatic ? "On" : "Off"}</button>
                  {item.action === "update" && item.latest && !review &&
                    <button type="button" className="pbtn" disabled={busy} onClick={() => setReview(item.latest)}>Review update</button>}
                </div>
                {review && <div className="component-review">
                  <p>Update Inspan to {review} and restart the service on <bdi>{view.machine}</bdi>? If the release changes the local worker, Inspan will prepare it first. Drawbar stays unchanged.</p>
                  <div className="component-actions">
                    <button type="button" className="pbtn" onClick={() => setReview(null)}>Cancel</button>
                    <button type="button" className="pbtn primary" disabled={busy} onClick={() => void install(review)}>Update Inspan to {review}</button>
                  </div>
                </div>}
              </>}
              {item.id === "drawbar" && view.drawbar && <DrawbarActions item={item} view={view} reload={() => load(false)} disabled={busy} />}
              {item.id === "sidepull" && <div className="component-actions"><button type="button" className="pbtn" onClick={() => choose("decisions")}>Manage local models</button></div>}
            </ComponentRow>
          ))}
        </ul>
      </>}
    </div>
  );
}
