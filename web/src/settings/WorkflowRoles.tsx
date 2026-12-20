import { useCallback, useEffect, useRef, useState } from "react";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { BLANK_FORM, effortChoice, poolChoice, poolInfo, settle, type Choice, type ModelsData, type PickerForm } from "./models";
import { stashTake, useAuthStash } from "./stash";
import {
  bindingDraftFrom,
  bindingIsActive,
  bindingModelChoice,
  bindingModelOf,
  bindingPayload,
  bindingProblem,
  bindingProviderChoice,
  bindingRowErrors,
  bindingSummary,
  isDriverWideProvider,
  move,
  resolveRoleAnchor,
  roleFallbackLabel,
  sameKey,
  settleBindingRow,
  sourceLabel,
  switchBindingMode,
  tierChoice,
  tierNameProblem,
  valueHoldsSecret,
  type BindingDraft,
  type BindingMode,
  type RowErrors,
  type WfData,
  type WfMsg,
  type WfOption,
  type WfRepoRoles,
  type WfRole,
  type WfState,
  type WfTier,
  type WfUnusedRoleBinding,
} from "./workflow";

export type WorkflowWriteFail = { text: string; reloaded: number | null; session: string | null; data: WfData | null };
export type WorkflowWriteResult = { fail: WorkflowWriteFail | null; data: WfData | null };
export type TierWrite = (method: "PUT" | "DELETE", tier: string, value: JsonValue, at?: { rev: number | null; session: string | null }) => Promise<WorkflowWriteResult>;
export type RoleWrite = (method: "PUT" | "DELETE", repo: string, role: string, value: JsonValue, at?: { rev: number | null; session: string | null }) => Promise<WorkflowWriteResult>;

const sessionOf = (data: WfData | null): string | null => (typeof data?.modelsSession === "string" ? data.modelsSession : null);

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

function withCurrent(choice: Choice, value: string, emptyLabel?: string): Choice {
  if (!value) {
    if (!choice.disabled && emptyLabel && !choice.options.some((o) => o.value === "")) {
      return { options: [{ value: "", label: emptyLabel }, ...choice.options], disabled: false };
    }
    return choice;
  }
  if (choice.options.some((o) => o.value === value)) return choice;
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

function ModelFields({ row, models, idp, onChange }: { row: PickerForm; models: ModelsData | null; idp: string; onChange: (next: PickerForm) => void }) {
  const fit = (r: PickerForm) => (models ? settleBindingRow(models, r) : r);
  const driverWide = isDriverWideProvider(models, row.provider);
  return (
    <>
      <div className="wf-grid wf-grid-3">
        <Pick id={`${idp}-provider`} label="Instance" choice={bindingProviderChoice(models, row.provider)} value={row.provider} onChange={(v) => onChange(fit({ ...row, provider: v }))} />
        <Pick
          id={`${idp}-model`}
          label="Model"
          choice={withCurrent(bindingModelChoice(models, row.provider), row.model, "Choose a model")}
          value={row.model}
          onChange={(v) => onChange(fit({ ...row, model: v }))}
        />
        <Pick
          id={`${idp}-effort`}
          label="Effort"
          choice={withCurrent(effortChoice(bindingModelOf(models, row.provider, row.model)), row.effort)}
          value={row.effort}
          onChange={(v) => onChange({ ...row, effort: v })}
        />
      </div>
      {driverWide ? <p className="wf-meta">{`Matches any enabled ${row.provider} instance offering this model.`}</p> : null}
    </>
  );
}

function PoolFields({ row, models, idp, onChange }: { row: PickerForm; models: ModelsData | null; idp: string; onChange: (next: PickerForm) => void }) {
  return (
    <>
      <Pick id={`${idp}-pool`} label="Pool" choice={withCurrent(poolChoice(models), row.pool, "Choose a pool")} value={row.pool} onChange={(v) => onChange({ ...row, pool: v })} />
      <p className="wf-meta">{poolInfo(models, row.pool)}</p>
    </>
  );
}

function ListRow({
  i,
  count,
  row,
  models,
  err,
  idp,
  onChange,
  onMove,
  onRemove,
}: {
  i: number;
  count: number;
  row: PickerForm;
  models: ModelsData | null;
  err: string | undefined;
  idp: string;
  onChange: (next: PickerForm) => void;
  onMove: (to: number) => void;
  onRemove: () => void;
}) {
  const fit = (r: PickerForm) => (models ? settleBindingRow(models, r) : r);
  const name = `Entry ${i + 1}`;
  const id = (part: string) => `${idp}-entry-${i}-${part}`;
  return (
    <li className="wf-rv" role="group" aria-label={name} aria-describedby={err ? id("err") : undefined}>
      <div className="wf-row">
        <span className="wf-name">{name}</span>
        <div className="wf-modes" role="group" aria-label={`${name} mode`}>
          <button className="pbtn" type="button" id={id("mode-model")} aria-pressed={row.mode === "model"} onClick={() => onChange(fit({ ...row, mode: "model" }))}>
            Specific model
          </button>
          <button className="pbtn" type="button" id={id("mode-pool")} aria-pressed={row.mode === "pool"} onClick={() => onChange(fit({ ...row, mode: "pool" }))}>
            Pool
          </button>
        </div>
        <button className="pbtn" type="button" id={id("up")} aria-label={`Move entry ${i + 1} up`} disabled={i === 0} onClick={() => onMove(i - 1)}>
          Up
        </button>
        <button className="pbtn" type="button" id={id("down")} aria-label={`Move entry ${i + 1} down`} disabled={i === count - 1} onClick={() => onMove(i + 1)}>
          Down
        </button>
        <button className="pbtn" type="button" id={id("remove")} aria-label={`Remove entry ${i + 1}`} onClick={onRemove}>
          Remove
        </button>
      </div>
      {row.mode === "model" ? <ModelFields row={row} models={models} idp={`${idp}-entry-${i}`} onChange={onChange} /> : <PoolFields row={row} models={models} idp={`${idp}-entry-${i}`} onChange={onChange} />}
      {err ? (
        <p className="wf-err" id={id("err")}>
          {err}
        </p>
      ) : null}
    </li>
  );
}

function BindingFields({
  draft,
  allowTier,
  tiers,
  models,
  rowErr,
  idp,
  onChange,
}: {
  draft: BindingDraft;
  allowTier: boolean;
  tiers: readonly WfTier[];
  models: ModelsData | null;
  rowErr: RowErrors;
  idp: string;
  onChange: (next: BindingDraft) => void;
}) {
  const modeBtn = (mode: BindingMode, label: string) => (
    <button
      className="pbtn"
      type="button"
      id={`${idp}-mode-${mode}`}
      aria-pressed={draft.mode === mode}
      onClick={() => onChange(switchBindingMode(draft, mode, models, tiers))}
    >
      {label}
    </button>
  );
  const pickedTier = draft.mode === "tier" ? tiers.find((t) => t.name === draft.tier) : undefined;
  return (
    <>
      <div className="wf-modes" role="group" aria-label="Binding mode">
        {modeBtn("model", "Specific model")}
        {modeBtn("pool", "Pool")}
        {allowTier ? modeBtn("tier", "Tier") : null}
        {modeBtn("list", "Fallback list")}
      </div>
      {draft.mode === "model" ? (
        <ModelFields row={draft.single} models={models} idp={idp} onChange={(single) => onChange({ ...draft, single })} />
      ) : draft.mode === "pool" ? (
        <PoolFields row={draft.single} models={models} idp={idp} onChange={(single) => onChange({ ...draft, single })} />
      ) : draft.mode === "tier" ? (
        <>
          <Pick id={`${idp}-tier`} label="Tier" choice={tierChoice(tiers, draft.tier)} value={draft.tier} onChange={(tier) => onChange({ ...draft, tier })} />
          {pickedTier ? (
            <p className="wf-meta">
              {`Resolves to ${pickedTier.target || pickedTier.line || "unset"} (${sourceLabel(pickedTier.source)}).`}
            </p>
          ) : draft.tier ? (
            <p className="wf-err">{`Tier ${draft.tier} is not defined.`}</p>
          ) : null}
        </>
      ) : (
        <>
          {draft.list.length ? (
            <ol className="wf-list" id={`${idp}-list`}>
              {draft.list.map((row, i) => (
                <ListRow
                  key={i}
                  i={i}
                  count={draft.list.length}
                  row={row}
                  models={models}
                  err={rowErr[i]}
                  idp={idp}
                  onChange={(nextRow) => onChange({ ...draft, list: draft.list.map((r, k) => (k === i ? nextRow : r)) })}
                  onMove={(to) => onChange({ ...draft, list: move(draft.list, i, to) })}
                  onRemove={() => onChange({ ...draft, list: draft.list.filter((_, k) => k !== i) })}
                />
              ))}
            </ol>
          ) : (
            <p className="wf-meta" id={`${idp}-list`}>
              No entries yet. Add a model or pool to save.
            </p>
          )}
          <div className="wf-row">
            <button
              className="pbtn"
              type="button"
              id={`${idp}-add`}
              onClick={() => onChange({ ...draft, list: [...draft.list, models ? settle(models, BLANK_FORM) : { ...BLANK_FORM }] })}
            >
              Add entry
            </button>
          </div>
        </>
      )}
    </>
  );
}

function isBindingDraft(v: unknown, allowTier: boolean): v is BindingDraft {
  if (!v || typeof v !== "object") return false;
  const d = v as Partial<BindingDraft>;
  const modes: readonly BindingMode[] = allowTier ? ["model", "pool", "tier", "list"] : ["model", "pool", "list"];
  return !!d.mode && modes.includes(d.mode) && !!d.single && typeof d.single === "object" && Array.isArray(d.list) && typeof d.tier === "string";
}

function syncEmptyDraft(draft: BindingDraft, models: ModelsData): BindingDraft {
  if (draft.mode === "model" && !draft.single.model && !draft.single.provider) {
    return { ...draft, single: settle(models, BLANK_FORM) };
  }
  if (draft.mode === "pool" && !draft.single.pool) {
    const next = settleBindingRow(models, { ...draft.single, mode: "pool" });
    if (next.pool) return { ...draft, single: next };
  }
  return draft;
}

interface TierEdit {
  id: number;
  add: boolean;
  tier: string;
  builtin: boolean;
  draft: BindingDraft;
  msg: WfMsg | null;
  rowErr: RowErrors;
  busy: boolean;
  rev: number | null;
  session: string | null;
  target: string | null;
  touched: boolean;
}

type TierStash = { ed: Omit<TierEdit, "id"> } | { held: true };

function tierStash(ed: TierEdit | null): TierStash | null {
  if (!ed) return null;
  const { id: _id, ...rest } = ed;
  return valueHoldsSecret([ed.tier, ed.draft]) ? { held: true } : { ed: { ...rest, busy: false, msg: null, rowErr: {} } };
}

function tierRestore(v: TierStash | null): { ed: TierEdit | null; said: WfMsg | null } {
  if (v && "held" in v) return { ed: null, said: { text: "Your tier edit from before you signed in was not kept: it may hold a secret.", tone: "bad" } };
  const ed = v && "ed" in v ? v.ed : null;
  const ok = !!ed && typeof ed.tier === "string" && typeof ed.add === "boolean" && isBindingDraft(ed.draft, false);
  return {
    ed: ok ? { ...ed, id: 1, busy: false, msg: { text: "Unsaved. Kept from before you signed in." }, rowErr: {}, touched: true } : null,
    said: null,
  };
}

export function TiersSection({
  s,
  models,
  opened,
  reset = 0,
  keep,
  write,
  onDirtyChange,
}: {
  s: WfState;
  models: ModelsData | null;
  opened: number;
  reset?: number;
  keep: boolean;
  write: TierWrite;
  onDirtyChange?: (dirty: boolean) => void;
}) {
  const tiers = s.data?.tiers ?? [];
  const topProblems = s.data?.tiersProblems ?? [];
  const [first] = useState(() => tierRestore(stashTake<TierStash>("workflow-tiers")));
  const nextId = useRef(first.ed ? 1 : 0);
  const busyOp = useRef(0);
  const [ed, setEdState] = useState<TierEdit | null>(first.ed);
  const [busyRow, setBusyRow] = useState("");
  const busyRowRef = useRef("");
  const [said, setSaid] = useState<WfMsg | null>(first.said);
  const edRef = useRef<TierEdit | null>(first.ed);
  useAuthStash("workflow-tiers", () => (keep ? tierStash(edRef.current) : null));
  const setEd = useCallback((f: (e: TierEdit | null) => TierEdit | null) => {
    edRef.current = f(edRef.current);
    setEdState(edRef.current);
  }, []);

  const dirtyCb = useRef(onDirtyChange);
  dirtyCb.current = onDirtyChange;
  useEffect(() => {
    dirtyCb.current?.(ed !== null);
  }, [ed]);
  useEffect(() => () => dirtyCb.current?.(false), []);

  const resetKey = `${opened}:${reset}`;
  const seenOpen = useRef(resetKey);
  useEffect(() => {
    if (seenOpen.current === resetKey) return;
    seenOpen.current = resetKey;
    setEd(() => null);
    setSaid(null);
  }, [resetKey, setEd]);

  useEffect(() => {
    if (!models) return;
    setEd((e) => {
      if (!e || e.touched) return e;
      const next = syncEmptyDraft(e.draft, models);
      return next === e.draft ? e : { ...e, draft: next };
    });
  }, [models, setEd]);

  const beginAdd = () => {
    if (edRef.current) return;
    setSaid(null);
    const id = ++nextId.current;
    setEd(() => ({
      id,
      add: true,
      tier: "",
      builtin: false,
      draft: bindingDraftFrom(undefined, models, { allowTier: false }),
      msg: null,
      rowErr: {},
      busy: false,
      rev: s.data?.modelsRev ?? null,
      session: sessionOf(s.data),
      target: null,
      touched: false,
    }));
  };

  const beginEdit = (t: WfTier) => {
    if (edRef.current) return;
    setSaid(null);
    const id = ++nextId.current;
    setEd(() => ({
      id,
      add: false,
      tier: t.name,
      builtin: t.builtin,
      draft: bindingDraftFrom(t.set ? t.value : undefined, models, { allowTier: false, fallbackValue: t.defaultValue }),
      msg: null,
      rowErr: {},
      busy: false,
      rev: s.data?.modelsRev ?? null,
      session: sessionOf(s.data),
      target: t.name,
      touched: t.set,
    }));
  };

  const save = async () => {
    const cur = edRef.current;
    if (!cur || cur.busy || (!cur.add && cur.target !== null && busyRowRef.current && sameKey(busyRowRef.current, cur.target))) return;
    const tierName = cur.tier.trim();
    const problem = (cur.add ? tierNameProblem(tierName, tiers) : "") || bindingProblem(cur.draft);
    if (problem) {
      setEd((e) => (e && e.id === cur.id ? { ...e, msg: { text: problem, tone: "bad" } } : e));
      return;
    }
    setEd((e) => (e && e.id === cur.id ? { ...e, busy: true, msg: { text: "Saving..." }, rowErr: {} } : e));
    const { fail } = await write("PUT", tierName, bindingPayload(cur.draft), { rev: cur.rev, session: cur.session ?? null });
    if (edRef.current?.id !== cur.id) return;
    if (fail) {
      setEd((e) => {
        if (!e || e.id !== cur.id) return e;
        if (!e.add && fail.reloaded !== null && e.target && !fail.data?.tiers.some((t) => t.name === e.target)) {
          return {
            ...e,
            busy: false,
            add: true,
            tier: "",
            builtin: false,
            target: null,
            rev: fail.reloaded,
            session: fail.session,
            msg: { text: `Tier ${e.target} changed while you edited it. Check the reloaded tiers and try again.`, tone: "bad" },
            rowErr: {},
          };
        }
        return {
          ...e,
          busy: false,
          ...(fail.reloaded !== null ? { rev: fail.reloaded, session: fail.session } : {}),
          msg: { text: fail.text, tone: "bad" },
          rowErr: bindingRowErrors(`tier ${tierName}`, fail.text),
        };
      });
      return;
    }
    setEd((e) => (e?.id === cur.id ? null : e));
    setSaid({ text: `Saved tier ${tierName}.`, tone: "good" });
  };

  const remove = async (t: WfTier) => {
    if (!t.editable || !t.set || busyRowRef.current || edRef.current?.busy) return;
    const op = ++busyOp.current;
    const activeEdId = edRef.current?.id ?? null;
    const draftAtStart = edRef.current?.draft;
    busyRowRef.current = t.name;
    setBusyRow(t.name);
    setSaid({ text: t.builtin ? `Resetting tier ${t.name}...` : `Clearing tier ${t.name}...` });
    const { fail, data } = await write("DELETE", t.name, null);
    if (busyOp.current === op) {
      busyRowRef.current = "";
      setBusyRow("");
    }
    if (fail) {
      if (busyOp.current === op) setSaid({ text: fail.text, tone: "bad" });
      return;
    }
    if (
      activeEdId !== null &&
      edRef.current?.id === activeEdId &&
      edRef.current.draft === draftAtStart &&
      !edRef.current.add &&
      edRef.current.target === t.name
    ) {
      setEd((e) => (e?.id === activeEdId && e.draft === draftAtStart ? null : e));
    }
    if (busyOp.current === op) {
      const remaining = data?.tiers.find((x) => x.set && x.name.toLowerCase() === t.name.toLowerCase());
      const text = remaining
        ? remaining.source === "user tier"
          ? `Removed tier ${t.name}; ${remaining.name} still overrides this tier.`
          : `Removed tier ${t.name}; ${remaining.name} is still saved in workflow.json (${sourceLabel(remaining.source)}).`
        : t.builtin
          ? `Reset tier ${t.name} to its built-in default.`
          : `Cleared tier ${t.name}.`;
      setSaid({ text, tone: "good" });
    }
  };

  const customCount = tiers.filter((t) => !t.builtin).length;
  const setCount = tiers.filter((t) => t.set).length;
  const curSummary = setCount ? `${setCount} saved${customCount ? ` · ${customCount} custom` : ""}` : "All built-in defaults";
  const nameErr = ed?.add && ed.touched ? tierNameProblem(ed.tier, tiers) : "";
  const clearingEd = !!ed && !ed.add && ed.target !== null && !!busyRow && sameKey(busyRow, ed.target);
  const edFrozen = !!ed && (ed.busy || clearingEd);
  const idp = "wf-tiers-ed";

  return (
    <section className="wf-sec" id="wf-sec-tiers" aria-labelledby="wf-tiers-h">
      <div className="wf-sec-h">
        <h3 tabIndex={-1} id="wf-tiers-h">Tiers</h3>
        <span className="wf-cur" id="wf-tiers-cur">
          {curSummary}
        </span>
      </div>
      <p className="wf-meta">
        Maps tier names under <code className="mono">tiers</code> in <code className="mono">workflow.json</code> to a model, pool, or ordered fallback list. Built-in tiers (<code className="mono">senior</code>,{" "}
        <code className="mono">mid</code>, <code className="mono">fast</code>) have defaults you can override; custom tiers can be referenced by repository role bindings below.
      </p>
      {topProblems.length ? (
        <div className="wf-probs" id="wf-tiers-problems">
          {topProblems.map((p, i) => (
            <p className="wf-err" key={i}>
              {p}
            </p>
          ))}
        </div>
      ) : null}
      {tiers.length ? (
        <ul className="wf-list wf-cards" id="wf-tiers-list">
          {tiers.map((t, ti) => {
            const label = t.line || t.target || (t.set ? bindingSummary(t.value) : t.defaultLine);
            const displayName = t.name || "(empty name)";
            const errId = t.problems.length ? `wf-tier-${t.name || `empty-${ti}`}-err` : undefined;
            return (
              <li key={t.name || `empty:${ti}`} className="wf-rov-row wf-item-card" data-tier={t.name} aria-describedby={errId}>
                <div className="wf-row">
                  <span className="wf-name mono">{displayName}</span>
                  <span className="wf-rov-tag">{t.builtin ? (t.set ? "built-in · overridden" : "built-in") : "custom"}</span>
                  <span className="wf-rov-src">{sourceLabel(t.source)}</span>
                  {t.editable ? (
                    <span className="wf-rov-acts">
                      <button
                        className="pbtn"
                        type="button"
                        aria-label={t.set ? `Edit tier ${t.name}` : `Override tier ${t.name}`}
                        disabled={!!busyRow || !!ed}
                        onClick={() => beginEdit(t)}
                      >
                        {t.set ? "Edit" : "Override"}
                      </button>
                      {t.set ? (
                        <button
                          className="pbtn"
                          type="button"
                          aria-label={t.builtin ? `Reset tier ${t.name}` : `Clear tier ${t.name}`}
                          disabled={!!busyRow || ed?.busy}
                          onClick={() => void remove(t)}
                        >
                          {t.builtin ? "Reset" : "Clear"}
                        </button>
                      ) : null}
                    </span>
                  ) : (
                    <span className="wf-rov-src">(fix its name in the file)</span>
                  )}
                </div>
                {label ? <p className="wf-rov-val mono">{label}</p> : null}
                {t.builtin && t.set && t.defaultLine ? <p className="wf-meta">{`Built-in default: ${t.defaultLine}`}</p> : null}
                {t.problems.length ? (
                  <div className="wf-probs" id={errId}>
                    {t.problems.map((p, i) => (
                      <p className="wf-err" key={i}>
                        {p}
                      </p>
                    ))}
                  </div>
                ) : null}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="wf-meta" id="wf-tiers-list">
          No tiers loaded.
        </p>
      )}
      {ed ? (
        <div className="wf-oved" id={idp} role="group" aria-labelledby={`${idp}-h`}>
          <h5 id={`${idp}-h`}>{ed.add ? "Add a custom tier" : ed.builtin ? `Override tier ${ed.tier}` : `Edit tier ${ed.tier}`}</h5>
          {ed.add ? (
            <div className="wf-field">
              <label htmlFor={`${idp}-name`}>Tier name</label>
              <input
                type="text"
                className="mono"
                id={`${idp}-name`}
                placeholder="e.g. deep-review"
                spellCheck={false}
                autoComplete="off"
                disabled={ed.busy}
                aria-invalid={nameErr ? "true" : undefined}
                aria-describedby={nameErr ? `${idp}-name-err` : undefined}
                value={ed.tier}
                onChange={(e) => setEd((x) => x && { ...x, tier: e.target.value, touched: true, msg: null })}
              />
              {nameErr ? (
                <p className="wf-err" id={`${idp}-name-err`}>
                  {nameErr}
                </p>
              ) : null}
            </div>
          ) : null}
          <div className="wf-fields" inert={edFrozen ? true : undefined}>
            <BindingFields
              draft={ed.draft}
              allowTier={false}
              tiers={tiers}
              models={models}
              rowErr={ed.rowErr}
              idp={idp}
              onChange={(draft) =>
                setEd((x) => (x && !x.busy && (x.add || !x.target || !busyRowRef.current || !sameKey(busyRowRef.current, x.target)) ? { ...x, draft, touched: true, rowErr: {}, msg: null } : x))
              }
            />
          </div>
          <div className="wf-acts">
            <button className="pbtn wf-go" type="button" id={`${idp}-save`} disabled={edFrozen} onClick={() => void save()}>
              Save tier
            </button>
            <button className="pbtn" type="button" id={`${idp}-cancel`} disabled={edFrozen} onClick={() => setEd(() => null)}>
              Cancel
            </button>
            <span className="wf-msg" data-tone={ed.msg?.tone} id={`${idp}-msg`} aria-live="polite">
              {ed.msg ? ed.msg.text : ""}
            </span>
          </div>
        </div>
      ) : null}
      <div className="wf-acts">
        {ed ? null : (
          <button className="pbtn" type="button" id="wf-tiers-add" disabled={!!busyRow} onClick={beginAdd}>
            Add tier
          </button>
        )}
        <span className="wf-msg" data-tone={said?.tone} id="wf-tiers-msg" aria-live="polite">
          {said ? said.text : ""}
        </span>
      </div>
    </section>
  );
}

interface RoleEdit {
  id: number;
  projectId: string | null;
  isUnused: boolean;
  repo: string;
  role: string;
  draft: BindingDraft;
  msg: WfMsg | null;
  rowErr: RowErrors;
  busy: boolean;
  rev: number | null;
  session: string | null;
  touched: boolean;
}

type RoleStash = { ed: Omit<RoleEdit, "id"> } | { held: true };

function roleStash(ed: RoleEdit | null): RoleStash | null {
  if (!ed) return null;
  const { id: _id, ...rest } = ed;
  return valueHoldsSecret([ed.repo, ed.role, ed.draft]) ? { held: true } : { ed: { ...rest, busy: false, msg: null, rowErr: {} } };
}

function roleRestore(v: RoleStash | null): { ed: RoleEdit | null; said: WfMsg | null } {
  if (v && "held" in v) return { ed: null, said: { text: "Your role edit from before you signed in was not kept: it may hold a secret.", tone: "bad" } };
  const ed = v && "ed" in v ? v.ed : null;
  const ok = !!ed && typeof ed.repo === "string" && !!ed.repo && typeof ed.role === "string" && !!ed.role && isBindingDraft(ed.draft, true);
  return {
    ed: ok
      ? {
          ...ed,
          id: 1,
          projectId: typeof ed.projectId === "string" ? ed.projectId : null,
          isUnused: ed.isUnused === true,
          busy: false,
          msg: { text: "Unsaved. Kept from before you signed in." },
          rowErr: {},
          touched: true,
        }
      : null,
    said: null,
  };
}

function RoleEditor({
  ed,
  tiers,
  models,
  idp,
  frozen,
  detachedNotice,
  onChange,
  onSave,
  onCancel,
}: {
  ed: RoleEdit;
  tiers: readonly WfTier[];
  models: ModelsData | null;
  idp: string;
  frozen: boolean;
  detachedNotice?: string | undefined;
  onChange: (draft: BindingDraft) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  return (
    <div className="wf-oved" id={idp} role="group" aria-labelledby={`${idp}-h`}>
      <h5 id={`${idp}-h`}>{`Edit role ${ed.role} for ${ed.repo}`}</h5>
      {detachedNotice ? <p className="wf-err">{detachedNotice}</p> : null}
      <div className="wf-fields" inert={frozen ? true : undefined}>
        <BindingFields draft={ed.draft} allowTier={true} tiers={tiers} models={models} rowErr={ed.rowErr} idp={idp} onChange={onChange} />
      </div>
      <div className="wf-acts">
        <button className="pbtn wf-go" type="button" id={`${idp}-save`} disabled={frozen || !!detachedNotice} onClick={onSave}>
          Save role binding
        </button>
        <button className="pbtn" type="button" id={`${idp}-cancel`} disabled={frozen} onClick={onCancel}>
          Cancel
        </button>
        <span className="wf-msg" data-tone={ed.msg?.tone} id={`${idp}-msg`} aria-live="polite">
          {ed.msg ? ed.msg.text : ""}
        </span>
      </div>
    </div>
  );
}

function RoleRow({
  group,
  groupIndex,
  r,
  editing,
  editDisabled,
  clearDisabled,
  onEdit,
  onClear,
  editor,
}: {
  group: WfRepoRoles;
  groupIndex: number;
  r: WfRole;
  editing: boolean;
  editDisabled: boolean;
  clearDisabled: boolean;
  onEdit: () => void;
  onClear: () => void;
  editor: React.ReactNode;
}) {
  const fallback = roleFallbackLabel(r);
  const hasBinding = r.set;
  const savedText = hasBinding ? (r.binding === null ? "null" : bindingSummary(r.binding) || JSON.stringify(r.binding)) : "";
  const showSavedSeparately = hasBinding && !bindingIsActive(r) && savedText;
  const errId = r.problems.length ? `wf-role-${groupIndex}-${r.role}-err` : undefined;
  return (
    <li className="wf-rov-row wf-role-row" data-role={r.role} aria-describedby={errId}>
      <div className="wf-row">
        <span className="wf-name mono">{r.role}</span>
        {r.side ? <span className="wf-rov-tag">{`${r.side} side`}</span> : null}
        {r.tier ? <span className="wf-rov-tag mono">{`tier ${r.tier}`}</span> : null}
        {r.seats > 1 ? <span className="wf-rov-tag">{`${r.seats} seats · ${r.minFamilies} ${r.minFamilies === 1 ? "family" : "families"}`}</span> : null}
        {fallback ? <span className="wf-rov-tag wf-tag-warn">{fallback}</span> : null}
        {group.editable && group.key ? (
          <span className="wf-rov-acts">
            <button className="pbtn" type="button" aria-label={hasBinding ? `Edit role ${r.role} for ${group.key}` : `Bind role ${r.role} for ${group.key}`} disabled={editDisabled} onClick={onEdit}>
              {hasBinding ? "Edit" : "Bind"}
            </button>
            {hasBinding ? (
              <button className="pbtn" type="button" aria-label={`Clear role ${r.role} for ${group.key}`} disabled={clearDisabled} onClick={onClear}>
                Clear
              </button>
            ) : null}
          </span>
        ) : null}
      </div>
      {r.description ? <p className="wf-meta">{r.description}</p> : null}
      {r.needs.length ? <p className="wf-meta">{`Needs: ${r.needs.join(", ")}`}</p> : null}
      <div className="wf-role-res">
        <span className="wf-rov-val mono">{r.target || r.line || "unset"}</span>
        <span className="wf-rov-src">{`${sourceLabel(r.source)}${r.via ? ` · via ${r.via}` : ""}`}</span>
      </div>
      {showSavedSeparately ? <p className="wf-meta">{`Saved binding: ${savedText}`}</p> : null}
      {r.info.map((line, i) => (
        <p className="wf-meta wf-role-info" key={i}>
          {line}
        </p>
      ))}
      {r.warnings.map((w, i) => (
        <p className="wf-warn" key={i}>
          {w}
        </p>
      ))}
      {r.problems.length ? (
        <div className="wf-probs" id={errId}>
          {r.problems.map((p, i) => (
            <p className="wf-err" key={i}>
              {p}
            </p>
          ))}
        </div>
      ) : null}
      {editing ? editor : null}
    </li>
  );
}

function UnusedRoleRow({
  group,
  groupIndex,
  rowIndex,
  u,
  editing,
  editDisabled,
  clearDisabled,
  onEdit,
  onClear,
  editor,
}: {
  group: WfRepoRoles;
  groupIndex: number;
  rowIndex: number;
  u: WfUnusedRoleBinding;
  editing: boolean;
  editDisabled: boolean;
  clearDisabled: boolean;
  onEdit: () => void;
  onClear: () => void;
  editor: React.ReactNode;
}) {
  const errId = u.problems.length ? `wf-unused-${groupIndex}-${u.role || `empty-${rowIndex}`}-err` : undefined;
  return (
    <li className="wf-rov-row wf-role-row" data-unused-role={u.role} aria-describedby={errId}>
      <div className="wf-row">
        <span className="wf-name mono">{u.role || "(empty name)"}</span>
        <span className="wf-rov-tag wf-tag-warn">{u.unused ? "unused binding" : "saved binding"}</span>
        {group.editable && group.key && u.editable ? (
          <span className="wf-rov-acts">
            <button className="pbtn" type="button" aria-label={`Edit binding ${u.role} for ${group.key}`} disabled={editDisabled} onClick={onEdit}>
              Edit
            </button>
            <button className="pbtn" type="button" aria-label={`Clear binding ${u.role} for ${group.key}`} disabled={clearDisabled} onClick={onClear}>
              Clear
            </button>
          </span>
        ) : !u.editable ? (
          <span className="wf-rov-src">(fix its name in the file)</span>
        ) : null}
      </div>
      <p className="wf-rov-val mono">{bindingSummary(u.binding) || JSON.stringify(u.binding)}</p>
      {u.warning ? <p className="wf-warn">{u.warning}</p> : null}
      {u.problems.length ? (
        <div className="wf-probs" id={errId}>
          {u.problems.map((p, i) => (
            <p className="wf-err" key={i}>
              {p}
            </p>
          ))}
        </div>
      ) : null}
      {editing ? editor : null}
    </li>
  );
}

export function RolesSection({
  s,
  models,
  opened,
  reset = 0,
  keep,
  write,
  onDirtyChange,
}: {
  s: WfState;
  models: ModelsData | null;
  opened: number;
  reset?: number;
  keep: boolean;
  write: RoleWrite;
  onDirtyChange?: (dirty: boolean) => void;
}) {
  const groups = s.data?.roles ?? [];
  const tiers = s.data?.tiers ?? [];
  const [first] = useState(() => roleRestore(stashTake<RoleStash>("workflow-roles")));
  const nextId = useRef(first.ed ? 1 : 0);
  const busyOp = useRef(0);
  const [ed, setEdState] = useState<RoleEdit | null>(first.ed);
  const [busyTarget, setBusyTarget] = useState<{ repo: string; role: string } | null>(null);
  const busyTargetRef = useRef<{ repo: string; role: string } | null>(null);
  const [said, setSaid] = useState<WfMsg | null>(first.said);
  const edRef = useRef<RoleEdit | null>(first.ed);
  useAuthStash("workflow-roles", () => (keep ? roleStash(edRef.current) : null));
  const setEd = useCallback((f: (e: RoleEdit | null) => RoleEdit | null) => {
    edRef.current = f(edRef.current);
    setEdState(edRef.current);
  }, []);

  const dirtyCb = useRef(onDirtyChange);
  dirtyCb.current = onDirtyChange;
  useEffect(() => {
    dirtyCb.current?.(ed !== null);
  }, [ed]);
  useEffect(() => () => dirtyCb.current?.(false), []);

  const resetKey = `${opened}:${reset}`;
  const seenOpen = useRef(resetKey);
  useEffect(() => {
    if (seenOpen.current === resetKey) return;
    seenOpen.current = resetKey;
    setEd(() => null);
    setSaid(null);
  }, [resetKey, setEd]);

  useEffect(() => {
    if (!models) return;
    setEd((e) => {
      if (!e || e.touched) return e;
      const next = syncEmptyDraft(e.draft, models);
      return next === e.draft ? e : { ...e, draft: next };
    });
  }, [models, setEd]);

  const beginEdit = (projectId: string | null, isUnused: boolean, repo: string, role: string, currentBinding: JsonValue, isSet: boolean, defaultTier?: string) => {
    if (edRef.current) return;
    setSaid(null);
    const id = ++nextId.current;
    setEd(() => ({
      id,
      projectId,
      isUnused,
      repo,
      role,
      draft: bindingDraftFrom(isSet && currentBinding !== null ? currentBinding : undefined, models, { allowTier: true, defaultTier, tiers }),
      msg: null,
      rowErr: {},
      busy: false,
      rev: s.data?.modelsRev ?? null,
      session: sessionOf(s.data),
      touched: isSet && currentBinding !== null,
    }));
  };

  const sameRoleTarget = (a: { repo: string; role: string }, b: { repo: string; role: string }) =>
    sameKey(a.repo, b.repo) && sameKey(a.role, b.role);

  const roleHasExactBinding = (data: WfData | null, repo: string, role: string) =>
    !!data?.roles.some(
      (g) =>
        g.key !== null &&
        sameKey(g.key, repo) &&
        (g.roles.some((r) => r.role === role && r.set) || g.unusedBindings.some((u) => u.role === role)),
    );

  const save = async () => {
    const cur = edRef.current;
    if (!cur || cur.busy || (busyTargetRef.current && sameRoleTarget(cur, busyTargetRef.current))) return;
    const problem = bindingProblem(cur.draft);
    if (problem) {
      setEd((e) => (e && e.id === cur.id ? { ...e, msg: { text: problem, tone: "bad" } } : e));
      return;
    }
    setEd((e) => (e && e.id === cur.id ? { ...e, busy: true, msg: { text: "Saving..." }, rowErr: {} } : e));
    const { fail } = await write("PUT", cur.repo, cur.role, bindingPayload(cur.draft), { rev: cur.rev, session: cur.session ?? null });
    if (edRef.current?.id !== cur.id) return;
    if (fail) {
      setEd((e) =>
        e && e.id === cur.id
          ? {
              ...e,
              busy: false,
              ...(fail.reloaded !== null ? { rev: fail.reloaded, session: fail.session } : {}),
              msg: { text: fail.text, tone: "bad" },
              rowErr: bindingRowErrors(`role ${cur.role}`, fail.text),
            }
          : e,
      );
      return;
    }
    setEd((e) => (e?.id === cur.id ? null : e));
    setSaid({ text: `Saved role ${cur.role} for ${cur.repo}.`, tone: "good" });
  };

  const clear = async (repo: string, role: string) => {
    if (busyTargetRef.current || edRef.current?.busy) return;
    const op = ++busyOp.current;
    const activeEdId = edRef.current?.id ?? null;
    const draftAtStart = edRef.current?.draft;
    const target = { repo, role };
    busyTargetRef.current = target;
    setBusyTarget(target);
    setSaid({ text: `Clearing role ${role} for ${repo}...` });
    const { fail, data } = await write("DELETE", repo, role, null);
    if (busyOp.current === op) {
      busyTargetRef.current = null;
      setBusyTarget(null);
    }
    if (fail) {
      if (busyOp.current === op) setSaid({ text: fail.text, tone: "bad" });
      return;
    }
    const cur = edRef.current;
    if (
      activeEdId !== null &&
      cur?.id === activeEdId &&
      cur.draft === draftAtStart &&
      sameRoleTarget(cur, target) &&
      (cur.role === role || !roleHasExactBinding(data, cur.repo, cur.role))
    ) {
      setEd((e) => (e?.id === activeEdId && e.draft === draftAtStart ? null : e));
    }
    if (busyOp.current === op) setSaid({ text: `Cleared role ${role} for ${repo}.`, tone: "good" });
  };

  const anchor = ed ? resolveRoleAnchor(s.data, ed) : null;
  const editingHere = (projectId: string | null, repo: string | null, role: string, isUnused: boolean) =>
    !!ed && !!anchor && repo !== null && anchor.repo === repo && anchor.role === role && anchor.projectId === projectId && anchor.isUnused === isUnused;
  const roleCount = groups.reduce((n, g) => n + g.roles.length, 0);
  const curSummary = groups.length ? `${groups.length} ${groups.length === 1 ? "repository" : "repositories"}${roleCount ? ` · ${roleCount} ${roleCount === 1 ? "role" : "roles"}` : ""}` : "None";
  const orphanEditor = !!ed && !anchor;
  const clearingEd = !!ed && !!busyTarget && sameRoleTarget(ed, busyTarget);
  const edFrozen = !!ed && (ed.busy || clearingEd);
  const detachedNotice = orphanEditor
    ? s.data?.projectsError
      ? "T3 projects could not load; reload Settings before saving this draft."
      : "This role is no longer listed in the current projects. Copy any values you want, or Cancel and choose an active role."
    : undefined;

  const renderEditor = (notice?: string) =>
    ed ? (
      <RoleEditor
        ed={ed}
        tiers={tiers}
        models={models}
        idp="wf-roles-ed"
        frozen={edFrozen}
        detachedNotice={notice}
        onChange={(draft) =>
          setEd((x) => (x && !x.busy && (!busyTargetRef.current || !sameRoleTarget(x, busyTargetRef.current)) ? { ...x, draft, touched: true, rowErr: {}, msg: null } : x))
        }
        onSave={() => void save()}
        onCancel={() => setEd(() => null)}
      />
    ) : null;

  return (
    <section className="wf-sec" id="wf-sec-roles" aria-labelledby="wf-roles-h">
      <div className="wf-sec-h">
        <h3 tabIndex={-1} id="wf-roles-h">Roles</h3>
        <span className="wf-cur" id="wf-roles-cur">
          {curSummary}
        </span>
      </div>
      <p className="wf-meta">
        Repository-declared roles from <code className="mono">.inspan.json</code> and saved bindings under <code className="mono">repos[&quot;owner/name&quot;].roles</code> in{" "}
        <code className="mono">workflow.json</code>. Unbound roles resolve through their declared tier, or fall back to <code className="mono">models.worker</code> or <code className="mono">models.reviewer</code>.
      </p>
      {said ? (
        <p className="wf-msg" data-tone={said.tone} id="wf-roles-msg" aria-live="polite">
          {said.text}
        </p>
      ) : (
        <p className="wf-msg" id="wf-roles-msg" aria-live="polite" />
      )}
      {groups.length ? (
        <div className="wf-role-groups" id="wf-roles-list">
          {groups.map((g, gi) => {
            const heading = g.title || g.key || g.repo || "Repository";
            const sub = g.title && (g.key || g.repo) ? g.key || g.repo : "";
            const gid = `wf-role-repo-${gi}`;
            const editDisabled = !!busyTarget || !!ed;
            const clearDisabled = !!busyTarget || !!ed?.busy;
            return (
              <div key={`${g.projectId ?? "saved"}:${g.key ?? g.repo ?? gi}`} className="wf-role-repo" role="group" aria-labelledby={`${gid}-h`}>
                <div className="wf-row wf-role-repo-h">
                  <h4 id={`${gid}-h`}>
                    {heading}
                    {sub ? (
                      <>
                        {" "}
                        <span className="mono wf-rov-where">{sub}</span>
                      </>
                    ) : null}
                  </h4>
                  {g.catalog ? <span className="wf-rov-src">{g.catalog}</span> : null}
                  {g.projectId === null ? <span className="wf-rov-tag">saved only</span> : null}
                </div>
                {!g.editable ? (
                  <p className="wf-meta">
                    {g.key ? "Fix this repository key in the file before editing bindings here." : "No git origin remote; role bindings cannot be saved for this repository."}
                  </p>
                ) : null}
                {g.problems.length ? (
                  <div className="wf-probs">
                    {g.problems.map((p, i) => (
                      <p className="wf-err" key={i}>
                        {p}
                      </p>
                    ))}
                  </div>
                ) : null}
                {g.roles.length ? (
                  <ul className="wf-list">
                    {g.roles.map((r) => (
                      <RoleRow
                        key={r.role}
                        group={g}
                        groupIndex={gi}
                        r={r}
                        editing={editingHere(g.projectId, g.key, r.role, false)}
                        editDisabled={editDisabled}
                        clearDisabled={clearDisabled}
                        onEdit={() => g.key && beginEdit(g.projectId, false, g.key, r.role, r.binding, r.set, r.tier)}
                        onClear={() => g.key && void clear(g.key, r.role)}
                        editor={renderEditor()}
                      />
                    ))}
                  </ul>
                ) : null}
                {g.unusedBindings.length ? (
                  <div className={g.roles.length ? "wf-unused-box" : undefined}>
                    {g.roles.length ? <p className="wf-meta wf-unused-h">Saved bindings not declared by this repository</p> : null}
                    <ul className="wf-list">
                      {g.unusedBindings.map((u, ui) => (
                        <UnusedRoleRow
                          key={u.role || `empty:${ui}`}
                          group={g}
                          groupIndex={gi}
                          rowIndex={ui}
                          u={u}
                          editing={editingHere(g.projectId, g.key, u.role, true)}
                          editDisabled={editDisabled}
                          clearDisabled={clearDisabled}
                          onEdit={() => g.key && beginEdit(g.projectId, true, g.key, u.role, u.binding, true)}
                          onClear={() => g.key && void clear(g.key, u.role)}
                          editor={renderEditor()}
                        />
                      ))}
                    </ul>
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      ) : (
        <p className="wf-meta" id="wf-roles-empty">
          No T3 project declares roles in <code className="mono">.inspan.json</code> and no role bindings are saved.
        </p>
      )}
      {orphanEditor ? renderEditor(detachedNotice) : null}
    </section>
  );
}
