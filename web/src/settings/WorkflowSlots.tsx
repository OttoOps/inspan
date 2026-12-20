import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import type { WorkflowSlot } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { useBoard, useBoardStore } from "../store/react";
import { asModelsData, BLANK_FORM, effortChoice, poolChoice, poolInfo, settle, type Choice, type ModelsData, type PickerForm } from "./models";
import { ApiError } from "../api/errors";
import { stashTake, useAuthStash } from "./stash";
import {
  wfRestore,
  wfStash,
  draftHoldsSecret,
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
  activeReview,
  workflowSummary,
  draftFrom,
  draftProblem,
  editDraft,
  jsonProblem,
  move,
  options,
  overrideDraft,
  overrideProblem,
  overrideRows,
  overrideValue,
  repoOptions,
  savedKey,
  reviewSkillOf,
  userEntry,
  WF_SLOTS,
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
  type OverrideRow,
  type ReviewArgsDraft,
  type RowErrors,
  type SlotDrafts,
  type WfData,
  type WfMsg,
  type WfEntry,
  type WfOption,
  type WfState,
} from "./workflow";
import { WorkflowGroup } from "./WorkflowGroup";
import { RolesSection, TiersSection, type RoleWrite, type TierWrite } from "./WorkflowRoles";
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

function Review({ value, skills, edit, idp = "wf" }: { value: string; skills: string[]; edit: Edit; idp?: string }) {
  const lead = [
    { value: "", label: "Choose a review skill" },
    { value: WF_NONE, label: "None: no review before the PR opens" },
  ];
  return (
    <div className="wf-field">
      <label htmlFor={`${idp}-review`}>Review skill</label>
      <select id={`${idp}-review`} value={value} onChange={(e) => edit("review", () => e.target.value)}>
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

function ReviewerRow({ i, count, row, models, err, edit, idp = "wf" }: { i: number; count: number; row: PickerForm; models: ModelsData | null; err: string | undefined; edit: Edit; idp?: string }) {
  const set = (next: (r: PickerForm) => PickerForm) => edit("reviewer", (l) => l.map((r, k) => (k === i ? next(r) : r)));
  const fit = (r: PickerForm) => (models ? settleReviewer(models, r) : r);
  const name = `Reviewer ${i + 1}`;
  const id = (part: string) => `${idp}-reviewer-${i}-${part}`;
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

function ReviewerHelp({ entry, review }: { entry: WfEntry; review: string }) {
  return (
    <>
      <p className="wf-meta" id="wf-reviewer-default">
        {WF_HELP.reviewer} Lists prefer a different model family from the worker. Independence depends on which worker runs.
        {review === "review-loop" && entry.skillDefault ? ` The review-loop default is ${entry.skillDefault}.` : ""}
      </p>
      <details className="conf-details">
        <summary>How fallback order works</summary>
        <p className="wf-meta">
          Inspan uses the first available reviewer from a different family. If all available reviewers share the worker’s family, Inspan picks the first and warns that the review is not independent.
        </p>
      </details>
    </>
  );
}

function Resolution({ lines }: { lines: string[] }) {
  if (!lines.length) return null;
  return (
    <details className="conf-details wf-resolution">
      <summary>View resolved configuration</summary>
      <pre tabIndex={0}>{lines.join("\n")}</pre>
    </details>
  );
}

function ReviewerModels({ off, s, models, write, edit, save, clear }: { off: boolean; s: WfState; models: ModelsData | null; write: OvWrite; edit: Edit; save: () => void; clear: () => void }) {
  const rows = s.draft.reviewer;
  const entry = s.data?.slots.reviewer;
  if (!rows || !entry) return null;
  const msg = s.msg.reviewer;
  const errs = s.rowErr.reviewer ?? {};
  return (
    <div className="wf-sub" id={off ? "wf-sec-reviewer-repo" : "wf-sec-reviewer"} role="group" aria-labelledby={off ? "wf-reviewer-repo-h" : "wf-reviewer-h"}>
      {off ? <RepoOnlyHead slot="reviewer" /> : <>
      <h4 tabIndex={-1} id="wf-reviewer-h">{WF_TITLES.reviewer}</h4>
      <ReviewerHelp entry={entry} review={activeReview(s.data)} />
      <div className="wf-fields" inert={s.busy.reviewer ? true : undefined}>
        {rows.length ? (
          <ol className="wf-list" id="wf-reviewer-list">
            {rows.map((row, i) => (
              <ReviewerRow key={i} i={i} count={rows.length} row={row} models={models} err={errs[i]} edit={edit} />
            ))}
          </ol>
        ) : (
          <p className="wf-meta" id="wf-reviewer-list">
            Uses the review skill’s model. Add a reviewer to override it.
          </p>
        )}
        <div className="wf-row">
          <button className="pbtn" type="button" id="wf-reviewer-add" onClick={() => edit("reviewer", (l) => [...l, models ? settle(models, BLANK_FORM) : { ...BLANK_FORM }])}>
            Add reviewer
          </button>
        </div>
      </div>
      <div className="wf-acts">
        <button className={s.dirty.reviewer ? "pbtn wf-go" : "pbtn"} type="button" id="wf-reviewer-save" disabled={saveBlocked(s, "reviewer")} onClick={save}>
          Save reviewer model
        </button>
        <button className="pbtn" type="button" id="wf-reviewer-clear" disabled={clearBlocked(s, "reviewer")} onClick={clear}>
          Use skill default
        </button>
        <span className="wf-msg" data-tone={msg?.tone} id="wf-reviewer-msg" aria-live="polite">
          {msg ? msg.text : ""}
        </span>
      </div>
      </>}
      <RepoOverrides slot="reviewer" s={s} models={models} write={write} />
    </div>
  );
}

function ReviewArgsFields({ a, disabled, set, idp = "wf" }: { a: ReviewArgsDraft; disabled: boolean; set: (patch: Partial<ReviewArgsDraft>) => void; idp?: string }) {
  if (a.form === "loop")
    return (
      <div className="wf-grid">
        <div className="wf-field">
          <label htmlFor={`${idp}-reviewArgs-rounds`}>Rounds</label>
          <input
            type="text"
            inputMode="numeric"
            id={`${idp}-reviewArgs-rounds`}
            placeholder="3"
            autoComplete="off"
            disabled={disabled}
            value={a.rounds}
            onChange={(e) => set({ rounds: e.target.value })}
          />
        </div>
        <div className="wf-field">
          <label htmlFor={`${idp}-reviewArgs-focus`}>Focus</label>
          <input type="text" id={`${idp}-reviewArgs-focus`} placeholder="None" autoComplete="off" disabled={disabled} value={a.focus} onChange={(e) => set({ focus: e.target.value })} />
        </div>
      </div>
    );
  return (
    <div className="wf-field">
      <label htmlFor={`${idp}-reviewArgs-raw`}>Arguments</label>
      <textarea
        className="mono wf-args"
        id={`${idp}-reviewArgs-raw`}
        rows={2}
        spellCheck={false}
        autoComplete="off"
        disabled={disabled}
        value={a.raw}
        onChange={(e) => set({ raw: e.target.value })}
      />
    </div>
  );
}

function ReviewArgsHelp() {
  return (
    <details className="conf-details">
      <summary>How review-loop uses rounds and focus</summary>
      <p className="wf-meta">
        The default is 3 rounds. The loop may add up to 2 more if requested or if evidence shows an unresolved “blocker” or “should” finding about security, permissions, authentication, data loss, state or concurrency. Focus adds a line to each reviewer’s brief. Saving or removing arguments leaves the skill in place.
      </p>
    </details>
  );
}

function RepoOnlyHead({ slot }: { slot: "reviewer" | "reviewArgs" }) {
  return (
    <>
      <h4 tabIndex={-1} id={`wf-${slot}-repo-h`}>{`${WF_TITLES[slot]} per repository`}</h4>
      <p className="wf-meta">Review is off in the user config, so this setting applies only where a repository turns review on.</p>
      <p className="wf-meta">{WF_HELP[slot]}</p>
      {slot === "reviewArgs" && <ReviewArgsHelp />}
    </>
  );
}

function ReviewArgs({ off, s, models, write, edit, save, clear }: { off: boolean; s: WfState; models: ModelsData | null; write: OvWrite; edit: Edit; save: () => void; clear: () => void }) {
  const a = s.draft.reviewArgs;
  const entry = s.data?.slots.reviewArgs;
  if (!a || !entry) return null;
  const msg = s.msg.reviewArgs;
  const set = (patch: Partial<ReviewArgsDraft>) => edit("reviewArgs", (x) => ({ ...x, ...patch }));
  const noSkill = !entry.skill;
  return (
    <div className="wf-sub" id={off ? "wf-sec-reviewArgs-repo" : "wf-sec-reviewArgs"} role="group" aria-labelledby={off ? "wf-reviewArgs-repo-h" : "wf-reviewArgs-h"}>
      {off ? <RepoOnlyHead slot="reviewArgs" /> : <>
      <h4 tabIndex={-1} id="wf-reviewArgs-h">{WF_TITLES.reviewArgs}</h4>
      <p className="wf-meta">{WF_HELP.reviewArgs}</p>
      {a.form === "loop" && <ReviewArgsHelp />}
      {noSkill ? (
        <p className="wf-meta" id="wf-reviewArgs-noskill">
          Choose a review skill above and save it before setting arguments.
        </p>
      ) : null}
      <div className="wf-fields" inert={s.busy.reviewArgs ? true : undefined}>
        <ReviewArgsFields a={a} disabled={noSkill} set={set} />
      </div>
      <div className="wf-acts">
        <button className={s.dirty.reviewArgs ? "pbtn wf-go" : "pbtn"} type="button" id="wf-reviewArgs-save" disabled={noSkill || saveBlocked(s, "reviewArgs")} onClick={save}>
          Save review arguments
        </button>
        <button className="pbtn" type="button" id="wf-reviewArgs-clear" disabled={clearBlocked(s, "reviewArgs")} onClick={clear}>
          Remove arguments
        </button>
        <span className="wf-msg" data-tone={msg?.tone} id="wf-reviewArgs-msg" aria-live="polite">
          {msg ? msg.text : ""}
        </span>
      </div>
      </>}
      <RepoOverrides slot="reviewArgs" s={s} models={models} write={write} />
    </div>
  );
}

type OvFail = { text: string; reloaded: number | null; session: string | null; data: WfData | null };
type OvWrite = (method: "PUT" | "DELETE", slot: WorkflowSlot, repo: string, value: JsonValue, at?: { rev: number | null; session: string | null }) => Promise<OvFail | null>;

const sessionOf = (data: WfData | null): string | null => (typeof data?.modelsSession === "string" ? data.modelsSession : null);

interface OvEdit {
  add: boolean;
  repo: string;
  slot: WorkflowSlot;
  draft: SlotDrafts;
  msg: WfMsg | null;
  rowErr: RowErrors;
  busy: boolean;
  rev: number | null;
  session: string | null;
  target: string | null;
}

type OvStash = { ed: OvEdit } | { held: true };

const KeepDrafts = createContext(false);

function ovStash(ed: OvEdit | null): OvStash | null {
  if (!ed) return null;
  return draftHoldsSecret(ed.draft) ? { held: true } : { ed: { ...ed, busy: false, msg: null, rowErr: {} } };
}

function ovRestore(v: OvStash | null): { ed: OvEdit | null; said: WfMsg | null } {
  if (v && "held" in v) return { ed: null, said: { text: "Your override edit from before you signed in was not kept: it may hold a secret.", tone: "bad" } };
  const ed = v && "ed" in v ? v.ed : null;
  const ok = !!ed && typeof ed.repo === "string" && WF_SLOTS.includes(ed.slot) && !!ed.draft && typeof ed.draft === "object";
  return { ed: ok ? { ...ed, busy: false, msg: null, rowErr: {} } : null, said: null };
}

function seeded(data: WfData | null, add: boolean, repo: string, slot: WorkflowSlot, value?: JsonValue): OvEdit {
  const entry = userEntry(data, repo);
  const v = value !== undefined ? value : entry ? overrideValue(entry, slot) : undefined;
  return { add, repo, slot, draft: withDraft({}, slot, overrideDraft(slot, v, reviewSkillOf(entry))), msg: null, rowErr: {}, busy: false, rev: data?.modelsRev ?? null, session: sessionOf(data), target: savedKey(data, repo) };
}

function OverrideFields({ ed, skills, models, reviewSkill, edit, idp }: { ed: OvEdit; skills: string[]; models: ModelsData | null; reviewSkill: string; edit: Edit; idp: string }) {
  const d = ed.draft;
  switch (ed.slot) {
    case "review":
      return d.review === undefined ? null : <Review value={d.review} skills={skills} edit={edit} idp={idp} />;
    case "passes":
      return d.passes ? <Passes list={d.passes} skills={skills} edit={edit} idp={idp} empty="No passes. Saving an empty list turns passes off for this repository." /> : null;
    case "credentials":
      return d.credentials ? (
        <Credentials rows={d.credentials} errs={ed.rowErr} skills={skills} edit={edit} idp={idp} empty="No renewals. Saving an empty list turns renewal off for this repository." />
      ) : null;
    case "delivery":
      return d.delivery ? <Delivery d={d.delivery} skills={skills} edit={edit} idp={idp} /> : null;
    case "reviewArgs": {
      const a = d.reviewArgs;
      if (!reviewSkill)
        return (
          <p className="wf-meta" id={`${idp}-noskill`}>
            The arguments are saved with this repository's review skill, and its override sets none. Add a Review override for it first.
          </p>
        );
      return a ? <ReviewArgsFields a={a} disabled={false} set={(patch) => edit("reviewArgs", (x) => ({ ...x, ...patch }))} idp={idp} /> : null;
    }
    case "reviewer": {
      const rows = d.reviewer ?? [];
      return (
        <>
          {rows.length ? (
            <ol className="wf-list" id={`${idp}-reviewer-list`}>
              {rows.map((row, i) => (
                <ReviewerRow key={i} i={i} count={rows.length} row={row} models={models} err={ed.rowErr[i]} edit={edit} idp={idp} />
              ))}
            </ol>
          ) : (
            <p className="wf-meta" id={`${idp}-reviewer-list`}>
              No reviewer model yet. Add one to save.
            </p>
          )}
          <div className="wf-row">
            <button className="pbtn" type="button" id={`${idp}-reviewer-add`} onClick={() => edit("reviewer", (l) => [...l, models ? settle(models, BLANK_FORM) : { ...BLANK_FORM }])}>
              Add reviewer
            </button>
          </div>
        </>
      );
    }
  }
}

function OverrideEditor({ ed, setEd, s, models, base, save }: { ed: OvEdit; setEd: (f: (e: OvEdit | null) => OvEdit | null) => void; s: WfState; models: ModelsData | null; base: string; save: () => void }) {
  const idp = `${base}-ed`;
  const listed = repoOptions(s.data);
  const repos = !ed.repo || listed.some((r) => r.key === ed.repo) ? listed : [{ key: ed.repo, label: ed.repo }, ...listed];
  const reviewSkill = reviewSkillOf(userEntry(s.data, ed.repo));
  const edit: Edit = (slot, change) =>
    setEd((e) => {
      const cur = e?.draft[slot];
      return e && cur !== undefined ? { ...e, draft: withDraft(e.draft, slot, change(cur)), rowErr: {}, msg: null } : e;
    });
  const blocked = ed.busy || !ed.repo || (ed.slot === "reviewArgs" && !reviewSkill);
  const title = ed.add ? "Add a repository override" : `Edit ${WF_TITLES[ed.slot].toLowerCase()} for ${ed.repo}`;
  return (
    <div className="wf-oved" id={idp} role="group" aria-labelledby={`${idp}-h`}>
      <h5 id={`${idp}-h`}>{title}</h5>
      {ed.add ? (
        repos.length ? (
          <div className="wf-grid">
            <div className="wf-field">
              <label htmlFor={`${idp}-repo`}>Repository</label>
              <select id={`${idp}-repo`} value={ed.repo} disabled={ed.busy} onChange={(e) => setEd((x) => x && seeded(s.data, true, e.target.value, x.slot))}>
                {ed.repo ? null : (
                  <option value="" disabled>
                    Choose a repository
                  </option>
                )}
                {repos.map((r) => (
                  <option key={r.key} value={r.key}>
                    {r.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="wf-field">
              <label htmlFor={`${idp}-slot`}>Setting</label>
              <select id={`${idp}-slot`} value={ed.slot} disabled={ed.busy} onChange={(e) => setEd((x) => x && seeded(s.data, true, x.repo, e.target.value as WorkflowSlot))}>
                {WF_SLOTS.map((slot) => (
                  <option key={slot} value={slot}>
                    {WF_TITLES[slot]}
                  </option>
                ))}
              </select>
            </div>
          </div>
        ) : (
          <p className="wf-meta" id={`${idp}-norepo`}>
            No T3 project or board ticket names a repository yet, so there is none to pick.
          </p>
        )
      ) : null}
      {ed.repo ? (
        <div className="wf-fields" inert={ed.busy ? true : undefined}>
          <OverrideFields ed={ed} skills={s.data?.skills ?? []} models={models} reviewSkill={reviewSkill} edit={edit} idp={idp} />
        </div>
      ) : null}
      <div className="wf-acts">
        <button className="pbtn wf-go" type="button" id={`${idp}-save`} disabled={blocked} onClick={save}>
          Save override
        </button>
        <button className="pbtn" type="button" id={`${idp}-cancel`} disabled={ed.busy} onClick={() => setEd(() => null)}>
          Cancel
        </button>
        <span className="wf-msg" data-tone={ed.msg?.tone} id={`${idp}-msg`} aria-live="polite">
          {ed.msg ? ed.msg.text : ""}
        </span>
      </div>
    </div>
  );
}

function RepoOverrides({ slot, s, models, write }: { slot: WorkflowSlot; s: WfState; models: ModelsData | null; write: OvWrite }) {
  const rows = overrideRows(s.data, slot);
  const part = `workflow-rov:${slot}` as const;
  const [first] = useState(() => ovRestore(stashTake<OvStash>(part)));
  const [ed, setEdState] = useState<OvEdit | null>(first.ed);
  const hasError = rows.some((row) => row.error);
  const [open, setOpen] = useState(first.ed !== null || first.said !== null || hasError);
  const [busyRow, setBusyRow] = useState("");
  const [said, setSaid] = useState<WfMsg | null>(first.said);
  const edRef = useRef<OvEdit | null>(first.ed);
  const keep = useContext(KeepDrafts);
  useAuthStash(part, () => (keep ? ovStash(edRef.current) : null));
  const setEd = useCallback((f: (e: OvEdit | null) => OvEdit | null) => {
    edRef.current = f(edRef.current);
    setEdState(edRef.current);
  }, []);
  const base = `wf-${slot}-rov`;
  const begin = (add: boolean, repo: string, value?: JsonValue) => {
    setSaid(null);
    setOpen(true);
    setEd(() => seeded(s.data, add, repo, slot, value));
  };
  const save = async () => {
    const cur = edRef.current;
    if (!cur || cur.busy) return;
    const problem = cur.repo ? overrideProblem(cur.slot, cur.draft) : "Choose a repository.";
    if (problem) {
      setEd((e) => e && { ...e, msg: { text: problem, tone: "bad" } });
      return;
    }
    setEd((e) => e && { ...e, busy: true, msg: { text: "Saving..." } });
    const fail = await write("PUT", cur.slot, cur.repo, payload(cur.slot, cur.draft), { rev: cur.rev, session: cur.session ?? null });
    if (fail) {
      setEd((e) => {
        if (!e) return e;
        if (fail.reloaded !== null && savedKey(fail.data, e.repo) !== e.target)
          return { ...e, busy: false, add: true, repo: "", rev: fail.reloaded, session: fail.session, target: null, msg: { text: `The saved override for ${e.repo} changed while you edited it. Choose the repository again.`, tone: "bad" }, rowErr: {} };
        return { ...e, busy: false, ...(fail.reloaded !== null ? { rev: fail.reloaded, session: fail.session } : {}), msg: { text: fail.text, tone: "bad" }, rowErr: rowErrors(e.slot, fail.text) };
      });
      return;
    }
    setEd(() => null);
    setSaid({ text: `Saved the ${WF_TITLES[cur.slot].toLowerCase()} override for ${cur.repo}.`, tone: "good" });
  };
  const remove = async (row: OverrideRow) => {
    if (!row.key || busyRow) return;
    setBusyRow(row.id);
    setSaid({ text: `Removing the override for ${row.key}...` });
    const fail = await write("DELETE", slot, row.key, null);
    setBusyRow("");
    setSaid(fail ? { text: fail.text, tone: "bad" } : { text: `Removed the ${WF_TITLES[slot].toLowerCase()} override for ${row.key}.`, tone: "good" });
  };
  const firstRepo = repoOptions(s.data)[0]?.key ?? "";
  return (
    <details className="wf-rov" id={base} open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary id={`${base}-sum`}>
        {`Per-repo overrides (${rows.length})`}
        {hasError && <span className="wf-err"> · Needs attention</span>}
        {ed && <span className="wf-warn"> · Unsaved</span>}
      </summary>
      <p className="wf-meta">
        A repository override wins over the user setting above for that repository. Yours are saved under <code className="mono">repos</code> in the user config; a repository's own{" "}
        <code className="mono">.inspan.json</code> or <code className="mono">AGENTS.md</code> is read-only here.
      </p>
      {rows.length ? (
        <ul className="wf-list" id={`${base}-list`}>
          {rows.map((row) => (
            <li key={row.id} className="wf-rov-row" data-layer={row.key === null ? "repo" : "user"} aria-describedby={row.error ? `${base}-${row.id}-err` : undefined}>
              <div className="wf-row">
                <span className="wf-name">
                  {row.name}
                  {row.where ? <span className="mono wf-rov-where">{" " + row.where}</span> : null}
                </span>
                <span className="wf-rov-src">{row.key === null ? row.source + " (read-only)" : row.fixInFile ? row.source + " (fix its key in the file)" : row.source}</span>
                {row.shadowed ? <span className="wf-rov-tag">Overridden by your repo override</span> : null}
                {row.key !== null && !row.fixInFile ? (
                  <span className="wf-rov-acts">
                    <button className="pbtn" type="button" aria-label={`Edit the override for ${row.key}`} disabled={!!busyRow || ed?.busy} onClick={() => begin(false, row.key ?? "", row.value)}>
                      Edit
                    </button>
                    <button className="pbtn" type="button" aria-label={`Remove the override for ${row.key}`} disabled={!!busyRow || ed?.busy} onClick={() => void remove(row)}>
                      Remove
                    </button>
                  </span>
                ) : null}
              </div>
              {row.text ? (
                <p className="wf-rov-val mono" data-shadowed={row.shadowed ? "true" : undefined}>
                  {row.text}
                </p>
              ) : null}
              {row.error ? (
                <p className="wf-err" id={`${base}-${row.id}-err`}>
                  {row.error}
                </p>
              ) : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="wf-meta" id={`${base}-list`}>
          No repository overrides this setting.
        </p>
      )}
      {ed ? <OverrideEditor ed={ed} setEd={setEd} s={s} models={models} base={base} save={() => void save()} /> : null}
      <div className="wf-acts">
        {ed ? null : (
          <button className="pbtn" type="button" id={`${base}-add`} onClick={() => begin(true, firstRepo)}>
            Add override
          </button>
        )}
        <span className="wf-msg" data-tone={said?.tone} id={`${base}-msg`} aria-live="polite">
          {said ? said.text : ""}
        </span>
      </div>
    </details>
  );
}

function Passes({ list, skills, edit, idp = "wf", empty = "No passes. Save the empty list to turn them off." }: { list: string[]; skills: string[]; edit: Edit; idp?: string; empty?: string }) {
  const [pick, setPick] = useState("");
  const free = skills.filter((n) => !list.includes(n));
  const chosen = free.includes(pick) ? pick : "";
  return (
    <>
      {list.length ? (
        <ol className="wf-list" id={`${idp}-passes-list`}>
          {list.map((name, i) => (
            <li key={i} className="wf-row">
              <span className="wf-name mono">{name + (skills.includes(name) ? "" : " (not installed)")}</span>
              <button className="pbtn" type="button" id={`${idp}-passes-up-${i}`} aria-label={`Move ${name} up`} disabled={i === 0} onClick={() => edit("passes", (l) => move(l, i, i - 1))}>
                Up
              </button>
              <button className="pbtn" type="button" id={`${idp}-passes-down-${i}`} aria-label={`Move ${name} down`} disabled={i === list.length - 1} onClick={() => edit("passes", (l) => move(l, i, i + 1))}>
                Down
              </button>
              <button className="pbtn" type="button" id={`${idp}-passes-remove-${i}`} aria-label={`Remove ${name}`} onClick={() => edit("passes", (l) => l.filter((_, k) => k !== i))}>
                Remove
              </button>
            </li>
          ))}
        </ol>
      ) : (
        <p className="wf-meta" id={`${idp}-passes-list`}>
          {empty}
        </p>
      )}
      <div className="wf-row">
        <select id={`${idp}-passes-add`} aria-label="Pass to add" value={chosen} onChange={(e) => setPick(e.target.value)}>
          <Options list={options(free, "", [{ value: "", label: free.length ? "Choose a skill" : "No other skills installed" }])} />
        </select>
        <button
          className="pbtn"
          type="button"
          id={`${idp}-passes-add-btn`}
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

function Credentials({ rows, errs, skills, edit, idp = "wf", empty = "No renewals. Save the empty list to turn renewal off." }: { rows: Drafts["credentials"]; errs: Record<number, string>; skills: string[]; edit: Edit; idp?: string; empty?: string }) {
  const set = (i: number, patch: Partial<Drafts["credentials"][number]>) =>
    edit("credentials", (l) => l.map((c, k) => (k === i ? { ...c, ...patch } : c)));
  return (
    <>
      {rows.length ? (
        <ol className="wf-list" id={`${idp}-cred-list`}>
          {rows.map((c, i) => (
            <li key={i} className="wf-cred">
              <div className="wf-row">
                <input
                  type="text"
                  className="mono"
                  id={`${idp}-cred-match-${i}`}
                  aria-label={`Pattern ${i + 1}`}
                  placeholder="Regular expression"
                  spellCheck={false}
                  autoComplete="off"
                  value={c.match}
                  aria-invalid={errs[i] ? "true" : undefined}
                  aria-describedby={errs[i] ? `${idp}-cred-err-${i}` : undefined}
                  onChange={(e) => set(i, { match: e.target.value })}
                />
                <select id={`${idp}-cred-skill-${i}`} aria-label={`Renewal skill ${i + 1}`} value={c.skill} onChange={(e) => set(i, { skill: e.target.value })}>
                  <Options list={options(skills, c.skill, [{ value: "", label: "Choose a skill" }])} />
                </select>
                <button className="pbtn" type="button" id={`${idp}-cred-remove-${i}`} aria-label={`Remove row ${i + 1}`} onClick={() => edit("credentials", (l) => l.filter((_, k) => k !== i))}>
                  Remove
                </button>
              </div>
              {errs[i] ? (
                <p className="wf-err" id={`${idp}-cred-err-${i}`}>
                  {errs[i]}
                </p>
              ) : null}
            </li>
          ))}
        </ol>
      ) : (
        <p className="wf-meta" id={`${idp}-cred-list`}>
          {empty}
        </p>
      )}
      <div className="wf-row">
        <button className="pbtn" type="button" id={`${idp}-cred-add`} onClick={() => edit("credentials", (l) => [...l, { match: "", skill: "" }])}>
          Add row
        </button>
      </div>
    </>
  );
}

function Delivery({ d, skills, edit, idp = "wf" }: { d: Drafts["delivery"]; skills: string[]; edit: Edit; idp?: string }) {
  const jsonErr = d.form === "steps" ? jsonProblem(d.json) : "";
  const setForm = (form: "mode" | "steps") => edit("delivery", (x) => setDeliveryForm(x, form));
  return (
    <>
      <div className="wf-modes" role="group" aria-label="Delivery form">
        <button className="pbtn" type="button" id={`${idp}-delivery-form-mode`} aria-pressed={d.form === "mode"} onClick={() => setForm("mode")}>
          Mode
        </button>
        <button className="pbtn" type="button" id={`${idp}-delivery-form-steps`} aria-pressed={d.form === "steps"} onClick={() => setForm("steps")}>
          Steps (JSON)
        </button>
      </div>
      {d.form === "mode" ? (
        <div className="wf-grid">
          <div className="wf-field">
            <label htmlFor={`${idp}-delivery-mode`}>Mode</label>
            <select id={`${idp}-delivery-mode`} value={d.mode} onChange={(e) => edit("delivery", (x) => ({ ...x, mode: e.target.value === "tag-deploy" ? "tag-deploy" : "merge" }))}>
              <option value="merge">merge</option>
              <option value="tag-deploy">tag-deploy</option>
            </select>
          </div>
          {d.mode === "tag-deploy" ? (
            <div className="wf-field">
              <label htmlFor={`${idp}-delivery-skill`}>Deploy skill</label>
              <select id={`${idp}-delivery-skill`} value={d.skill} onChange={(e) => edit("delivery", (x) => ({ ...x, skill: e.target.value }))}>
                <Options list={options(skills, d.skill, [{ value: "", label: "Choose a skill" }])} />
              </select>
            </div>
          ) : null}
        </div>
      ) : (
        <div className="wf-field">
          <label htmlFor={`${idp}-delivery-json`}>The delivery block</label>
          <textarea
            id={`${idp}-delivery-json`}
            className="wf-json"
            spellCheck={false}
            aria-invalid={jsonErr ? "true" : undefined}
            aria-describedby={`${idp}-delivery-json-err`}
            value={d.json}
            onChange={(e) => edit("delivery", (x) => ({ ...x, json: e.target.value, jsonEdited: true }))}
          />
          <p className="wf-err" id={`${idp}-delivery-json-err`}>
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

function Section({ slot, s, models, write, edit, save, clear, children }: { slot: WorkflowSlot; s: WfState; models: ModelsData | null; write: OvWrite; edit: Edit; save: () => void; clear: () => void; children?: ReactNode }) {
  const msg = s.msg[slot];
  const related: WorkflowSlot[] = slot === "review" ? [slot, "reviewer", "reviewArgs"] : [slot];
  const reviewer = slot === "review" && !s.data?.slots.review?.off && s.draft.review !== WF_NONE ? s.data?.slots.reviewer : undefined;
  const lines = [s.data?.slots[slot]?.line, reviewer?.line].filter((line): line is string => !!line);
  const problems = lines.some((line) => /\b(?:SKIP|PROBLEM:|WARNING:)/.test(line));
  return (
    <WorkflowGroup
      id={slot}
      title={WF_TITLES[slot]}
      description={WF_HELP[slot]}
      current={workflowSummary(s.data, slot)}
      detail={reviewer ? workflowSummary(s.data, "reviewer") : undefined}
      dirty={related.some((key) => !!s.dirty[key])}
      saving={related.some((key) => !!s.busy[key])}
      problem={problems || related.some((key) => s.msg[key]?.tone === "bad" || overrideRows(s.data, key).some((row) => row.error))}
    >
      {problems && <p className="wf-warn">{lines.join(" ")}</p>}
      {slot === "review" && (
        <p className="wf-meta">Choose None to skip review before opening a PR. Changing or restoring the skill removes its saved arguments.</p>
      )}
      {slot === "credentials" && (
        <p className="wf-meta">When a command fails, match its output against a Rust regular expression to choose a renewal skill.</p>
      )}
      {slot === "delivery" && (
        <p className="wf-meta">Use Mode for merge or tag-deploy. Use Steps (JSON) for custom steps or closeAfter.</p>
      )}
      <div className="wf-fields" inert={s.busy[slot] ? true : undefined}>
        <Fields slot={slot} s={s} edit={edit} />
      </div>
      <div className="wf-acts">
        <button className={s.dirty[slot] ? "pbtn wf-go" : "pbtn"} type="button" id={`wf-${slot}-save`} disabled={saveBlocked(s, slot)} onClick={save}>
          {`Save ${WF_TITLES[slot].toLowerCase()}`}
        </button>
        <button className="pbtn" type="button" id={`wf-${slot}-clear`} disabled={clearBlocked(s, slot)} onClick={clear}>
          Restore default
        </button>
        <span className="wf-msg" data-tone={msg?.tone} id={`wf-${slot}-msg`} role="status">
          {msg ? msg.text : ""}
        </span>
      </div>
      <RepoOverrides slot={slot} s={s} models={models} write={write} />
      {children}
      {!problems && <Resolution lines={lines} />}
    </WorkflowGroup>
  );
}

export function WorkflowSlots({
  active,
  opened = 0,
  reset = 0,
  keep = false,
  onDirtyChange,
  onBusyChange,
  onSlotState,
}: {
  active: boolean;
  opened?: number;
  reset?: number;
  keep?: boolean;
  onDirtyChange?: (dirty: boolean) => void;
  onBusyChange?: (busy: boolean) => void;
  onSlotState?: (dirty: boolean, busy: boolean) => void;
}) {
  const store = useBoardStore();
  const models = asModelsData(useBoard((b) => b.models.data));
  const [first] = useState(() => wfRestore(stashTake<WfStash>("workflow")));
  const st = useRef<WfState>(first);
  const [view, setView] = useState<WfState>(first);
  const edited = Object.values(view.dirty).some(Boolean);
  const writing = Object.values(view.busy).some(Boolean);
  useEffect(() => {
    onSlotState?.(edited, writing);
  }, [edited, writing, onSlotState]);
  const dirtyParts = useRef({ tiers: false, roles: false });
  const inFlight = useRef(0);
  const reportDirty = useCallback(
    (part: "tiers" | "roles", dirty: boolean) => {
      if (dirtyParts.current[part] === dirty) return;
      dirtyParts.current[part] = dirty;
      onDirtyChange?.(dirtyParts.current.tiers || dirtyParts.current.roles);
    },
    [onDirtyChange],
  );
  const onTiersDirty = useCallback((dirty: boolean) => reportDirty("tiers", dirty), [reportDirty]);
  const onRolesDirty = useCallback((dirty: boolean) => reportDirty("roles", dirty), [reportDirty]);
  const busyCb = useRef(onBusyChange);
  busyCb.current = onBusyChange;
  const trackWrite = useCallback(async <T,>(run: () => Promise<T>): Promise<T> => {
    inFlight.current += 1;
    if (inFlight.current === 1) busyCb.current?.(true);
    try {
      return await run();
    } finally {
      inFlight.current -= 1;
      if (inFlight.current === 0) busyCb.current?.(false);
    }
  }, []);
  useEffect(() => () => busyCb.current?.(false), []);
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

  const writeOverride: OvWrite = async (method, slot, repo, value, at) => {
    const rev = at ? at.rev : st.current.data?.modelsRev;
    const session = at ? at.session : sessionOf(st.current.data);
    if (typeof rev !== "number") return { text: "The workflow config has not loaded yet.", reloaded: null, session: null, data: null };
    const seq = ++reqSeq.current;
    try {
      const reply = method === "PUT" ? await store.settings.putRepoOverride(slot, repo, value, rev, session) : await store.settings.clearRepoOverride(slot, repo, rev, session);
      const d = asWorkflow(reply);
      const next = d && applySnapshot(st.current, d, seq);
      if (next) commit(next);
      announce(`${WF_TITLES[slot]} override for ${repo} ${method === "PUT" ? "saved" : "removed"}.`);
      return null;
    } catch (err) {
      const message = errText(err);
      announce(message, true);
      if (err instanceof ApiError && err.status === 409) {
        await refresh();
        return { text: message, reloaded: st.current.data?.modelsRev ?? null, session: sessionOf(st.current.data), data: st.current.data };
      }
      void refresh();
      return { text: message, reloaded: null, session: null, data: null };
    }
  };

  const writeTier: TierWrite = (method, tier, value, at) =>
    trackWrite(async () => {
      const rev = at ? at.rev : st.current.data?.modelsRev;
      const session = at ? at.session : sessionOf(st.current.data);
      if (typeof rev !== "number") return { fail: { text: "The workflow config has not loaded yet.", reloaded: null, session: null, data: null }, data: null };
      const seq = ++reqSeq.current;
      try {
        const reply = method === "PUT" ? await store.settings.putWorkflowTier(tier, value, rev, session) : await store.settings.clearWorkflowTier(tier, rev, session);
        const d = asWorkflow(reply);
        const next = d && applySnapshot(st.current, d, seq);
        if (next) commit(next);
        announce(`Tier ${tier} ${method === "PUT" ? "saved" : "cleared"}.`);
        return { fail: null, data: next?.data ?? d ?? st.current.data };
      } catch (err) {
        const message = errText(err);
        announce(message, true);
        if (err instanceof ApiError && err.status === 409) {
          await refresh();
          return { fail: { text: message, reloaded: st.current.data?.modelsRev ?? null, session: sessionOf(st.current.data), data: st.current.data }, data: st.current.data };
        }
        void refresh();
        return { fail: { text: message, reloaded: null, session: null, data: null }, data: null };
      }
    });

  const writeRole: RoleWrite = (method, repo, role, value, at) =>
    trackWrite(async () => {
      const rev = at ? at.rev : st.current.data?.modelsRev;
      const session = at ? at.session : sessionOf(st.current.data);
      if (typeof rev !== "number") return { fail: { text: "The workflow config has not loaded yet.", reloaded: null, session: null, data: null }, data: null };
      const seq = ++reqSeq.current;
      try {
        const reply = method === "PUT" ? await store.settings.putRepoRole(repo, role, value, rev, session) : await store.settings.clearRepoRole(repo, role, rev, session);
        const d = asWorkflow(reply);
        const next = d && applySnapshot(st.current, d, seq);
        if (next) commit(next);
        announce(`Role ${role} for ${repo} ${method === "PUT" ? "saved" : "cleared"}.`);
        return { fail: null, data: next?.data ?? d ?? st.current.data };
      } catch (err) {
        const message = errText(err);
        announce(message, true);
        if (err instanceof ApiError && err.status === 409) {
          await refresh();
          return { fail: { text: message, reloaded: st.current.data?.modelsRev ?? null, session: sessionOf(st.current.data), data: st.current.data }, data: st.current.data };
        }
        void refresh();
        return { fail: { text: message, reloaded: null, session: null, data: null }, data: null };
      }
    });

  const [expanded, setExpanded] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const box = root.current;
    if (!box) return;
    const sync = () => setExpanded(!box.querySelector(".wf-fold:not([open])"));
    box.addEventListener("toggle", sync, true);
    return () => box.removeEventListener("toggle", sync, true);
  }, []);
  const d = view.data;
  const problems = d ? [d.configError, ...d.configProblems].filter(Boolean) : [];
  const errs = [view.loadErr, d && d.projectsError ? "Projects: " + d.projectsError : ""].filter(Boolean);
  let body: ReactNode = null;
  if (d)
    body = (
      <>
        {WF_SECTIONS.map((slot) => (
          <Section key={slot} slot={slot} s={view} models={models} write={writeOverride} edit={edit} save={() => void write(slot, "PUT")} clear={() => void write(slot, "DELETE")}>
            {slot === "review" ? (
              <>
                <ReviewerModels off={view.draft.review === WF_NONE} s={view} models={models} write={writeOverride} edit={edit} save={() => void write("reviewer", "PUT")} clear={() => void write("reviewer", "DELETE")} />
                <ReviewArgs off={view.draft.review === WF_NONE} s={view} models={models} write={writeOverride} edit={edit} save={() => void write("reviewArgs", "PUT")} clear={() => void write("reviewArgs", "DELETE")} />
              </>
            ) : null}
          </Section>
        ))}
        <TiersSection s={view} models={models} opened={opened} reset={reset} keep={keep} write={writeTier} onDirtyChange={onTiersDirty} />
        <RolesSection s={view} models={models} opened={opened} reset={reset} keep={keep} write={writeRole} onDirtyChange={onRolesDirty} />
      </>
    );
  else if (!view.loadErr) body = <p className="wf-meta">Loading the workflow config...</p>;

  return (
    <div className="wf-box" id="settings-workflow" ref={root}>
      <div className="wf-intro">
        <p className="wf-meta">
          Save each section separately. Roles use the changes the next time they check their settings.
        </p>
        {d && (
          <button type="button" className="linkish" onClick={() => {
            for (const fold of root.current?.querySelectorAll<HTMLDetailsElement>(".wf-fold") ?? []) fold.open = !expanded;
            setExpanded(!expanded);
          }}>
            {expanded ? "Collapse all" : "Expand all"}
          </button>
        )}
      </div>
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
      <KeepDrafts.Provider value={keep}>{body}</KeepDrafts.Provider>
      {d && <p className="wf-meta wf-path">Workflow file <code className="mono" id="wf-path">{d.configPath}</code></p>}
      <p className="sr" role="status" aria-live="polite">
        {said.urgent ? "" : said.text}
      </p>
      <p className="sr" role="alert">
        {said.urgent ? said.text : ""}
      </p>
    </div>
  );
}
