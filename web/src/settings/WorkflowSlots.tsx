import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type { WorkflowSlot } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { useBoard, useBoardStore } from "../store/react";
import { asModelsData, BLANK_FORM, effortChoice, poolChoice, poolInfo, settle, type Choice, type ModelsData, type PickerForm } from "./models";
import { stashTake, useAuthStash } from "./stash";
import {
  wfRestore,
  wfStash,
  type WfStash,
  WF_HELP,
  WF_NONE,
  WF_SECTIONS,
  WF_TITLES,
  applySnapshot,
  asWorkflow,
  busyFor,
  clearBlocked,
  currentLine,
  draftFrom,
  draftProblem,
  editDraft,
  jsonProblem,
  move,
  options,
  overridesFor,
  reviewerModelChoice,
  reviewerModelOf,
  reviewerProviderChoice,
  settleReviewer,
  payload,
  rowErrors,
  saveBlocked,
  resetDrafts,
  seedMissing,
  setDeliveryForm,
  withDraft,
  type Drafts,
  type ReviewArgsDraft,
  type WfEntry,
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

function withCurrent(choice: Choice, value: string): Choice {
  if (!value || choice.options.some((o) => o.value === value)) return choice;
  return { options: [...choice.options, { value, label: value + " (not offered)" }], disabled: false };
}

function Pick({ id, label, choice, value, onChange }: { id: string; label: string; choice: Choice; value: string; onChange: (v: string) => void }) {
  return (
    <div className="wf-field">
      <label htmlFor={id}>{label}</label>
      <select id={id} value={value} disabled={choice.disabled} onChange={(e) => onChange(e.target.value)}>
        <Options list={choice.options} />
      </select>
    </div>
  );
}

function ReviewerRow({ i, count, row, models, err, edit }: { i: number; count: number; row: PickerForm; models: ModelsData | null; err: string | undefined; edit: Edit }) {
  const set = (next: (r: PickerForm) => PickerForm) => edit("reviewer", (l) => l.map((r, k) => (k === i ? next(r) : r)));
  const fit = (r: PickerForm) => (models ? settleReviewer(models, r) : r);
  const name = `Reviewer ${i + 1}`;
  const id = (part: string) => `wf-reviewer-${i}-${part}`;
  return (
    <li className="wf-rv" role="group" aria-label={name} aria-describedby={err ? id("err") : undefined}>
      <div className="wf-row">
        <span className="wf-name">{name}</span>
        <div className="wf-modes" role="group" aria-label={`${name} mode`}>
          <button className="pbtn" type="button" id={id("mode-model")} aria-pressed={row.mode === "model"} onClick={() => set((r) => fit({ ...r, mode: "model" }))}>
            Specific model
          </button>
          <button className="pbtn" type="button" id={id("mode-pool")} aria-pressed={row.mode === "pool"} onClick={() => set((r) => fit({ ...r, mode: "pool" }))}>
            Pool
          </button>
        </div>
        <button className="pbtn" type="button" id={id("up")} aria-label={`Move reviewer ${i + 1} up`} disabled={i === 0} onClick={() => edit("reviewer", (l) => move(l, i, i - 1))}>
          Up
        </button>
        <button className="pbtn" type="button" id={id("down")} aria-label={`Move reviewer ${i + 1} down`} disabled={i === count - 1} onClick={() => edit("reviewer", (l) => move(l, i, i + 1))}>
          Down
        </button>
        <button className="pbtn" type="button" id={id("remove")} aria-label={`Remove reviewer ${i + 1}`} onClick={() => edit("reviewer", (l) => l.filter((_, k) => k !== i))}>
          Remove
        </button>
      </div>
      {row.mode === "model" ? (
        <div className="wf-grid wf-grid-3">
          <Pick id={id("provider")} label="Instance" choice={withCurrent(reviewerProviderChoice(models), row.provider)} value={row.provider} onChange={(v) => set((r) => fit({ ...r, provider: v }))} />
          <Pick id={id("model")} label="Model" choice={withCurrent(reviewerModelChoice(models, row.provider), row.model)} value={row.model} onChange={(v) => set((r) => fit({ ...r, model: v }))} />
          <Pick
            id={id("effort")}
            label="Effort"
            choice={withCurrent(effortChoice(reviewerModelOf(models, row.provider, row.model)), row.effort)}
            value={row.effort}
            onChange={(v) => set((r) => ({ ...r, effort: v }))}
          />
        </div>
      ) : (
        <>
          <Pick id={id("pool")} label="Pool" choice={withCurrent(poolChoice(models), row.pool)} value={row.pool} onChange={(v) => set((r) => ({ ...r, pool: v }))} />
          <p className="wf-meta">{poolInfo(models, row.pool)}</p>
        </>
      )}
      {err ? (
        <p className="wf-err" id={id("err")}>
          {err}
        </p>
      ) : null}
    </li>
  );
}

function DefaultText({ entry }: { entry: WfEntry }) {
  return (
    <>
      {"Clear removes "}
      <code className="mono">models.reviewer</code>
      {", so the review skill picks its own reviewer."}
      {entry.skillDefault ? ` review-loop's built-in default is ${entry.skillDefault}.` : ""}
    </>
  );
}

function ReviewerModels({ s, models, edit, save, clear }: { s: WfState; models: ModelsData | null; edit: Edit; save: () => void; clear: () => void }) {
  const rows = s.draft.reviewer;
  const entry = s.data?.slots.reviewer;
  if (!rows || !entry) return null;
  const msg = s.msg.reviewer;
  const errs = s.rowErr.reviewer ?? {};
  return (
    <div className="wf-sub" id="wf-sec-reviewer" role="group" aria-labelledby="wf-reviewer-h">
      <h4 id="wf-reviewer-h">{WF_TITLES.reviewer}</h4>
      <p className="wf-meta">{WF_HELP.reviewer}</p>
      <p className="wf-meta" id="wf-reviewer-default">
        <DefaultText entry={entry} />
      </p>
      <div className="wf-fields" inert={s.busy.reviewer ? true : undefined}>
        {rows.length ? (
          <ol className="wf-list" id="wf-reviewer-list">
            {rows.map((row, i) => (
              <ReviewerRow key={i} i={i} count={rows.length} row={row} models={models} err={errs[i]} edit={edit} />
            ))}
          </ol>
        ) : (
          <p className="wf-meta" id="wf-reviewer-list">
            No reviewer model in the user config. Add one to save; Clear leaves the choice to the review skill.
          </p>
        )}
        <div className="wf-row">
          <button className="pbtn" type="button" id="wf-reviewer-add" onClick={() => edit("reviewer", (l) => [...l, models ? settle(models, BLANK_FORM) : { ...BLANK_FORM }])}>
            Add reviewer
          </button>
        </div>
      </div>
      <Overrides slot="reviewer" s={s} />
      <div className="wf-acts">
        <button className="pbtn wf-go" type="button" id="wf-reviewer-save" disabled={saveBlocked(s, "reviewer")} onClick={save}>
          Save reviewer model
        </button>
        <button className="pbtn" type="button" id="wf-reviewer-clear" aria-label="Clear reviewer model" disabled={clearBlocked(s, "reviewer")} onClick={clear}>
          Clear
        </button>
        <span className="wf-msg" data-tone={msg?.tone} id="wf-reviewer-msg" aria-live="polite">
          {msg ? msg.text : ""}
        </span>
      </div>
    </div>
  );
}

function Overrides({ slot, s }: { slot: WorkflowSlot; s: WfState }) {
  const ovr = overridesFor(s.data, slot);
  if (!ovr.length) return null;
  return (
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
  );
}

function ReviewArgs({ s, edit, save, clear }: { s: WfState; edit: Edit; save: () => void; clear: () => void }) {
  const a = s.draft.reviewArgs;
  const entry = s.data?.slots.reviewArgs;
  if (!a || !entry) return null;
  const msg = s.msg.reviewArgs;
  const set = (patch: Partial<ReviewArgsDraft>) => edit("reviewArgs", (x) => ({ ...x, ...patch }));
  const noSkill = !entry.skill;
  const loop = a.form === "loop";
  return (
    <div className="wf-sub" id="wf-sec-reviewArgs" role="group" aria-labelledby="wf-reviewArgs-h">
      <h4 id="wf-reviewArgs-h">{WF_TITLES.reviewArgs}</h4>
      <p className="wf-meta">{WF_HELP.reviewArgs}</p>
      {noSkill ? (
        <p className="wf-meta" id="wf-reviewArgs-noskill">
          The arguments are saved with the review skill in the user config, and it sets none. Choose a reviewer above and save it first.
        </p>
      ) : null}
      <div className="wf-fields" inert={s.busy.reviewArgs ? true : undefined}>
        {loop ? (
          <div className="wf-grid">
            <div className="wf-field">
              <label htmlFor="wf-reviewArgs-rounds">Rounds</label>
              <input
                type="text"
                inputMode="numeric"
                id="wf-reviewArgs-rounds"
                placeholder="3"
                autoComplete="off"
                disabled={noSkill}
                value={a.rounds}
                onChange={(e) => set({ rounds: e.target.value })}
              />
            </div>
            <div className="wf-field">
              <label htmlFor="wf-reviewArgs-focus">Focus</label>
              <input
                type="text"
                id="wf-reviewArgs-focus"
                placeholder="None"
                autoComplete="off"
                disabled={noSkill}
                value={a.focus}
                onChange={(e) => set({ focus: e.target.value })}
              />
            </div>
          </div>
        ) : (
          <div className="wf-field">
            <label htmlFor="wf-reviewArgs-raw">Arguments</label>
            <textarea
              className="mono wf-args"
              id="wf-reviewArgs-raw"
              rows={2}
              spellCheck={false}
              autoComplete="off"
              disabled={noSkill}
              value={a.raw}
              onChange={(e) => set({ raw: e.target.value })}
            />
          </div>
        )}
      </div>
      <Overrides slot="reviewArgs" s={s} />
      <div className="wf-acts">
        <button className="pbtn wf-go" type="button" id="wf-reviewArgs-save" disabled={noSkill || saveBlocked(s, "reviewArgs")} onClick={save}>
          Save review arguments
        </button>
        <button className="pbtn" type="button" id="wf-reviewArgs-clear" aria-label="Clear review arguments" disabled={clearBlocked(s, "reviewArgs")} onClick={clear}>
          Clear
        </button>
        <span className="wf-msg" data-tone={msg?.tone} id="wf-reviewArgs-msg" aria-live="polite">
          {msg ? msg.text : ""}
        </span>
      </div>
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

function Section({ slot, s, edit, save, clear, children }: { slot: WorkflowSlot; s: WfState; edit: Edit; save: () => void; clear: () => void; children?: ReactNode }) {
  const msg = s.msg[slot];
  const reviewer = slot === "review" ? s.data?.slots.reviewer : undefined;
  const shown = reviewer && !s.data?.slots.review?.off;
  return (
    <section className="wf-sec" id={`wf-sec-${slot}`} aria-labelledby={`wf-${slot}-h`}>
      <div className="wf-sec-h">
        <h3 id={`wf-${slot}-h`}>{WF_TITLES[slot]}</h3>
        <span className="wf-curs">
          <span className="wf-cur" id={`wf-${slot}-cur`}>
            {currentLine(s.data, slot)}
          </span>
          {shown ? (
            <span className="wf-cur mono" id="wf-reviewer-cur">
              {reviewer.line}
            </span>
          ) : null}
        </span>
      </div>
      <p className="wf-meta">{WF_HELP[slot]}</p>
      <div className="wf-fields" inert={s.busy[slot] ? true : undefined}>
        <Fields slot={slot} s={s} edit={edit} />
      </div>
      <Overrides slot={slot} s={s} />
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
      {children}
    </section>
  );
}

export function WorkflowSlots({ active, opened = 0, keep = false }: { active: boolean; opened?: number; keep?: boolean }) {
  const store = useBoardStore();
  const models = asModelsData(useBoard((b) => b.models.data));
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
    void store.refreshModels();
  }, [active, opened, refresh, commit, store]);

  const edit: Edit = useCallback((slot, change) => commit(editDraft(st.current, slot, change)), [commit]);

  const write = async (slot: WorkflowSlot, method: "PUT" | "DELETE") => {
    const s = st.current;
    if (busyFor(s, slot)) return;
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
      const reply =
        method === "PUT"
          ? await store.settings.putWorkflowSlot(slot, value)
          : slot === "reviewArgs"
            ? await store.settings.putWorkflowSlot(slot, { skill: s.data?.slots.reviewArgs?.skill ?? "", args: null })
            : await store.settings.clearWorkflowSlot(slot);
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
      void refresh();
    }
  };

  const d = view.data;
  const problems = d ? [d.configError, ...d.configProblems].filter(Boolean) : [];
  const errs = [view.loadErr, d && d.projectsError ? "Projects: " + d.projectsError : ""].filter(Boolean);
  let body: ReactNode = null;
  if (d)
    body = WF_SECTIONS.map((slot) => (
      <Section key={slot} slot={slot} s={view} edit={edit} save={() => void write(slot, "PUT")} clear={() => void write(slot, "DELETE")}>
        {slot === "review" && view.draft.review !== WF_NONE ? (
          <>
            <ReviewerModels s={view} models={models} edit={edit} save={() => void write("reviewer", "PUT")} clear={() => void write("reviewer", "DELETE")} />
            <ReviewArgs s={view} edit={edit} save={() => void write("reviewArgs", "PUT")} clear={() => void write("reviewArgs", "DELETE")} />
          </>
        ) : null}
      </Section>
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
