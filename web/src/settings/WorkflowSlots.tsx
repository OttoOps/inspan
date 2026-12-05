import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type { WorkflowSlot } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { useBoardStore } from "../store/react";
import { stashTake, useAuthStash } from "./stash";
import {
  wfRestore,
  wfStash,
  type WfStash,
  WF_HELP,
  WF_NONE,
  WF_SLOTS,
  WF_TITLES,
  applySnapshot,
  asWorkflow,
  clearBlocked,
  currentLine,
  draftFrom,
  draftProblem,
  editDraft,
  jsonProblem,
  move,
  options,
  overridesFor,
  payload,
  rowErrors,
  saveBlocked,
  resetDrafts,
  seedMissing,
  setDeliveryForm,
  withDraft,
  type Drafts,
  type WfOption,
  type WfState,
} from "./workflow";
import "./workflow.css";

type Edit = <S extends WorkflowSlot>(slot: S, change: (d: Drafts[S]) => Drafts[S]) => void;

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const isAbort = (e: unknown) => (e as { name?: unknown } | null)?.name === "AbortError";

function Options({ list }: { list: WfOption[] }) {
  return (
    <>
      {list.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </>
  );
}

function Review({ value, skills, edit }: { value: string; skills: string[]; edit: Edit }) {
  const lead = [
    { value: "", label: "Choose a reviewer" },
    { value: WF_NONE, label: "None: no review before the PR opens" },
  ];
  return (
    <div className="wf-field">
      <label htmlFor="wf-review">Reviewer</label>
      <select id="wf-review" value={value} onChange={(e) => edit("review", () => e.target.value)}>
        <Options list={options(skills, value, lead)} />
      </select>
    </div>
  );
}

function Passes({ list, skills, edit }: { list: string[]; skills: string[]; edit: Edit }) {
  const [pick, setPick] = useState("");
  const free = skills.filter((n) => !list.includes(n));
  const chosen = free.includes(pick) ? pick : "";
  return (
    <>
      {list.length ? (
        <ol className="wf-list" id="wf-passes-list">
          {list.map((name, i) => (
            <li key={i} className="wf-row">
              <span className="wf-name mono">{name + (skills.includes(name) ? "" : " (not installed)")}</span>
              <button className="pbtn" type="button" id={`wf-passes-up-${i}`} aria-label={`Move ${name} up`} disabled={i === 0} onClick={() => edit("passes", (l) => move(l, i, i - 1))}>
                Up
              </button>
              <button className="pbtn" type="button" id={`wf-passes-down-${i}`} aria-label={`Move ${name} down`} disabled={i === list.length - 1} onClick={() => edit("passes", (l) => move(l, i, i + 1))}>
                Down
              </button>
              <button className="pbtn" type="button" id={`wf-passes-remove-${i}`} aria-label={`Remove ${name}`} onClick={() => edit("passes", (l) => l.filter((_, k) => k !== i))}>
                Remove
              </button>
            </li>
          ))}
        </ol>
      ) : (
        <p className="wf-meta" id="wf-passes-list">
          No passes. Saving an empty list turns passes off; Clear returns to the default.
        </p>
      )}
      <div className="wf-row">
        <select id="wf-passes-add" aria-label="Pass to add" value={chosen} onChange={(e) => setPick(e.target.value)}>
          <Options list={options(free, "", [{ value: "", label: free.length ? "Choose a skill" : "No other skills installed" }])} />
        </select>
        <button
          className="pbtn"
          type="button"
          id="wf-passes-add-btn"
          disabled={!chosen}
          onClick={() => {
            if (!chosen) return;
            setPick("");
            edit("passes", (l) => [...l, chosen]);
          }}
        >
          Add pass
        </button>
      </div>
    </>
  );
}

function Credentials({ rows, errs, skills, edit }: { rows: Drafts["credentials"]; errs: Record<number, string>; skills: string[]; edit: Edit }) {
  const set = (i: number, patch: Partial<Drafts["credentials"][number]>) =>
    edit("credentials", (l) => l.map((c, k) => (k === i ? { ...c, ...patch } : c)));
  return (
    <>
      {rows.length ? (
        <ol className="wf-list" id="wf-cred-list">
          {rows.map((c, i) => (
            <li key={i} className="wf-cred">
              <div className="wf-row">
                <input
                  type="text"
                  className="mono"
                  id={`wf-cred-match-${i}`}
                  aria-label={`Pattern ${i + 1}`}
                  placeholder="Regular expression"
                  spellCheck={false}
                  autoComplete="off"
                  value={c.match}
                  aria-invalid={errs[i] ? "true" : undefined}
                  aria-describedby={errs[i] ? `wf-cred-err-${i}` : undefined}
                  onChange={(e) => set(i, { match: e.target.value })}
                />
                <select id={`wf-cred-skill-${i}`} aria-label={`Renewal skill ${i + 1}`} value={c.skill} onChange={(e) => set(i, { skill: e.target.value })}>
                  <Options list={options(skills, c.skill, [{ value: "", label: "Choose a skill" }])} />
                </select>
                <button className="pbtn" type="button" id={`wf-cred-remove-${i}`} aria-label={`Remove row ${i + 1}`} onClick={() => edit("credentials", (l) => l.filter((_, k) => k !== i))}>
                  Remove
                </button>
              </div>
              {errs[i] ? (
                <p className="wf-err" id={`wf-cred-err-${i}`}>
                  {errs[i]}
                </p>
              ) : null}
            </li>
          ))}
        </ol>
      ) : (
        <p className="wf-meta" id="wf-cred-list">
          No renewals. Saving an empty list turns renewal off; Clear returns to the default.
        </p>
      )}
      <div className="wf-row">
        <button className="pbtn" type="button" id="wf-cred-add" onClick={() => edit("credentials", (l) => [...l, { match: "", skill: "" }])}>
          Add row
        </button>
      </div>
    </>
  );
}

function Delivery({ d, skills, edit }: { d: Drafts["delivery"]; skills: string[]; edit: Edit }) {
  const jsonErr = d.form === "steps" ? jsonProblem(d.json) : "";
  const setForm = (form: "mode" | "steps") => edit("delivery", (x) => setDeliveryForm(x, form));
  return (
    <>
      <div className="wf-modes" role="group" aria-label="Delivery form">
        <button className="pbtn" type="button" id="wf-delivery-form-mode" aria-pressed={d.form === "mode"} onClick={() => setForm("mode")}>
          Mode
        </button>
        <button className="pbtn" type="button" id="wf-delivery-form-steps" aria-pressed={d.form === "steps"} onClick={() => setForm("steps")}>
          Steps (JSON)
        </button>
      </div>
      {d.form === "mode" ? (
        <div className="wf-grid">
          <div className="wf-field">
            <label htmlFor="wf-delivery-mode">Mode</label>
            <select id="wf-delivery-mode" value={d.mode} onChange={(e) => edit("delivery", (x) => ({ ...x, mode: e.target.value === "tag-deploy" ? "tag-deploy" : "merge" }))}>
              <option value="merge">merge</option>
              <option value="tag-deploy">tag-deploy</option>
            </select>
          </div>
          {d.mode === "tag-deploy" ? (
            <div className="wf-field">
              <label htmlFor="wf-delivery-skill">Deploy skill</label>
              <select id="wf-delivery-skill" value={d.skill} onChange={(e) => edit("delivery", (x) => ({ ...x, skill: e.target.value }))}>
                <Options list={options(skills, d.skill, [{ value: "", label: "Choose a skill" }])} />
              </select>
            </div>
          ) : null}
        </div>
      ) : (
        <div className="wf-field">
          <label htmlFor="wf-delivery-json">The delivery block</label>
          <textarea
            id="wf-delivery-json"
            className="wf-json"
            spellCheck={false}
            aria-invalid={jsonErr ? "true" : undefined}
            aria-describedby="wf-delivery-json-err"
            value={d.json}
            onChange={(e) => edit("delivery", (x) => ({ ...x, json: e.target.value, jsonEdited: true }))}
          />
          <p className="wf-err" id="wf-delivery-json-err">
            {jsonErr}
          </p>
        </div>
      )}
    </>
  );
}

function Fields({ slot, s, edit }: { slot: WorkflowSlot; s: WfState; edit: Edit }) {
  const skills = s.data?.skills ?? [];
  const d = s.draft;
  if (slot === "review") return d.review === undefined ? null : <Review value={d.review} skills={skills} edit={edit} />;
  if (slot === "passes") return d.passes ? <Passes list={d.passes} skills={skills} edit={edit} /> : null;
  if (slot === "credentials") return d.credentials ? <Credentials rows={d.credentials} errs={s.rowErr.credentials ?? {}} skills={skills} edit={edit} /> : null;
  return d.delivery ? <Delivery d={d.delivery} skills={skills} edit={edit} /> : null;
}

function Section({ slot, s, edit, save, clear }: { slot: WorkflowSlot; s: WfState; edit: Edit; save: () => void; clear: () => void }) {
  const msg = s.msg[slot];
  const ovr = overridesFor(s.data, slot);
  return (
    <section className="wf-sec" id={`wf-sec-${slot}`} aria-labelledby={`wf-${slot}-h`}>
      <div className="wf-sec-h">
        <h3 id={`wf-${slot}-h`}>{WF_TITLES[slot]}</h3>
        <span className="wf-cur" id={`wf-${slot}-cur`}>
          {currentLine(s.data, slot)}
        </span>
      </div>
      <p className="wf-meta">{WF_HELP[slot]}</p>
      <div className="wf-fields" inert={s.busy[slot] ? true : undefined}>
        <Fields slot={slot} s={s} edit={edit} />
      </div>
      {ovr.length ? (
        <div className="wf-ovr" id={`wf-${slot}-ovr`}>
          <p className="wf-meta">Repo overrides take precedence over the user setting above for those projects:</p>
          <ul id={`wf-${slot}-ovr-list`}>
            {ovr.map((o, i) => (
              <li key={i} className={o.bad ? "bad" : undefined}>
                {o.text}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <div className="wf-acts">
        <button className="pbtn wf-go" type="button" id={`wf-${slot}-save`} disabled={saveBlocked(s, slot)} onClick={save}>
          {`Save ${WF_TITLES[slot].toLowerCase()}`}
        </button>
        <button className="pbtn" type="button" id={`wf-${slot}-clear`} disabled={clearBlocked(s, slot)} onClick={clear}>
          Clear
        </button>
        <span className="wf-msg" data-tone={msg?.tone} id={`wf-${slot}-msg`} role="status">
          {msg ? msg.text : ""}
        </span>
      </div>
    </section>
  );
}

export function WorkflowSlots({ active, opened = 0, keep = false }: { active: boolean; opened?: number; keep?: boolean }) {
  const store = useBoardStore();
  const [first] = useState(() => wfRestore(stashTake<WfStash>("workflow")));
  const st = useRef<WfState>(first);
  const [view, setView] = useState<WfState>(first);
  useAuthStash("workflow", () => (keep ? wfStash(st.current) : null));
  const reqSeq = useRef(0);
  const loads = useRef(new Set<AbortController>());
  const [said, setSaid] = useState({ text: "", urgent: false });
  const sayTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const commit = useCallback((next: WfState) => {
    st.current = next;
    setView(next);
  }, []);

  const announce = useCallback((text: string, urgent = false) => {
    if (sayTimer.current) clearTimeout(sayTimer.current);
    setSaid({ text: "", urgent });
    sayTimer.current = setTimeout(() => setSaid({ text, urgent }), 60);
  }, []);

  useEffect(() => {
    const pending = loads.current;
    return () => {
      for (const ctl of pending) ctl.abort();
      pending.clear();
      if (sayTimer.current) clearTimeout(sayTimer.current);
    };
  }, []);

  const refresh = useCallback(async () => {
    if (store.getState().auth) return false;
    const seq = ++reqSeq.current;
    const ctl = new AbortController();
    loads.current.add(ctl);
    try {
      const d = asWorkflow(await store.settings.workflow(ctl.signal));
      const next = d && applySnapshot(st.current, d, seq);
      if (!next) return false;
      commit(next);
      return true;
    } catch (err) {
      if (isAbort(err)) return false;
      if (seq >= st.current.appliedSeq) commit({ ...st.current, loadErr: "Could not load the workflow config: " + errText(err) });
      return false;
    } finally {
      loads.current.delete(ctl);
    }
  }, [store, commit]);

  const seenOpen = useRef(opened);
  useEffect(() => {
    if (seenOpen.current === opened) return;
    seenOpen.current = opened;
    commit(resetDrafts(st.current));
  }, [opened, commit]);

  useEffect(() => {
    if (!active) return;
    commit(seedMissing(st.current));
    void refresh();
  }, [active, opened, refresh, commit]);

  const edit: Edit = useCallback((slot, change) => commit(editDraft(st.current, slot, change)), [commit]);

  const write = async (slot: WorkflowSlot, method: "PUT" | "DELETE") => {
    const s = st.current;
    if (s.busy[slot]) return;
    let value: JsonValue = null;
    if (method === "PUT") {
      const problem = draftProblem(slot, s.draft);
      if (problem) {
        commit({ ...s, msg: { ...s.msg, [slot]: { text: problem, tone: "bad" } } });
        return;
      }
      value = payload(slot, s.draft);
    }
    const seq = ++reqSeq.current;
    const sent = s.draft[slot];
    const verb = method === "PUT" ? "saved" : "cleared";
    commit({ ...s, busy: { ...s.busy, [slot]: true }, msg: { ...s.msg, [slot]: { text: method === "PUT" ? "Saving..." : "Clearing..." } } });
    try {
      const reply = method === "PUT" ? await store.settings.putWorkflowSlot(slot, value) : await store.settings.clearWorkflowSlot(slot);
      const now = st.current;
      const kept = now.draft[slot] !== sent;
      const base: WfState = {
        ...now,
        dirty: { ...now.dirty, [slot]: kept },
        draft: kept ? now.draft : withDraft(now.draft, slot, undefined),
        rowErr: { ...now.rowErr, [slot]: {} },
        busy: { ...now.busy, [slot]: false },
        msg: { ...now.msg, [slot]: { text: method === "PUT" ? "Saved." : "Cleared.", tone: "good" } },
      };
      const d = asWorkflow(reply);
      const next = (d && applySnapshot(base, d, seq)) || { ...base, draft: withDraft(base.draft, slot, draftFrom(base.data, slot)) };
      commit(next);
      announce(WF_TITLES[slot] + " " + verb + ": " + currentLine(next.data, slot) + ".");
    } catch (err) {
      const message = errText(err);
      const now = st.current;
      commit({
        ...now,
        busy: { ...now.busy, [slot]: false },
        rowErr: { ...now.rowErr, [slot]: rowErrors(slot, message) },
        msg: { ...now.msg, [slot]: { text: message, tone: "bad" } },
      });
      announce(message, true);
    }
  };

  const d = view.data;
  const problems = d ? [d.configError, ...d.configProblems].filter(Boolean) : [];
  const errs = [view.loadErr, d && d.projectsError ? "Projects: " + d.projectsError : ""].filter(Boolean);
  let body: ReactNode = null;
  if (d)
    body = WF_SLOTS.map((slot) => (
      <Section key={slot} slot={slot} s={view} edit={edit} save={() => void write(slot, "PUT")} clear={() => void write(slot, "DELETE")} />
    ));
  else if (!view.loadErr) body = <p className="wf-meta">Loading the workflow config...</p>;

  return (
    <div className="wf-box" id="settings-workflow">
      <p className="wf-meta">
        {"Writes the user layer of "}
        <code className="mono" id="wf-path">
          {d ? d.configPath : "the Inspan workflow config"}
        </code>
        . Each section saves on its own; Save settings below does not include them. Changes apply to the next role that looks the slot up.
      </p>
      {errs.length ? (
        <p className="wf-msg" data-tone="bad" id="wf-load-err">
          {errs.join(" · ")}
        </p>
      ) : null}
      {problems.length ? (
        <p className="wf-msg" data-tone="bad" id="wf-config-err">
          {"The workflow config has problems, and the roles ignore it until they are fixed: " + problems.join("; ")}
        </p>
      ) : null}
      {body}
      <p className="sr" role="status" aria-live="polite">
        {said.urgent ? "" : said.text}
      </p>
      <p className="sr" role="alert">
        {said.urgent ? said.text : ""}
      </p>
    </div>
  );
}
