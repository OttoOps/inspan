import { useEffect, useRef, useState, type RefObject } from "react";
import type { LaunchOverrideRole as Role } from "../api/board";
import { ApiError } from "../api/errors";
import type { LaunchChoice } from "../api/generated/LaunchChoice";
import type { OverrideTarget } from "../api/generated/OverrideTarget";
import { badgeSummary } from "../launch/badges";
import { formatModelChoice, reserveNote, sourceLabel } from "../launch/refs";
import { plain } from "../panes/markdown";
import { useBoardStore } from "../store/react";
import { configForm, overrideProblem, savePayload, settle, type ModelsData, type PickerForm } from "./models";
import { SectionSummary } from "./SectionSummary";
import { LineText, PickerFields } from "./PickerFields";
import { stashTake, useAuthStash } from "./stash";

const roles = ["ticket", "worker"] as const;
const names = { ticket: "Ticket", worker: "Worker" };
const stash = "models:overrides";

interface Draft {
  form: PickerForm;
  rev: number;
  session: string | null;
}

interface Edits {
  open: string | null;
  drafts: Record<string, Draft>;
}

function editorId(target: OverrideTarget) {
  return target.kind === "repo" ? target.id.replace(/[A-Z]/g, (c) => c.toLowerCase()) : target.id;
}

function afterWrite(drafts: Edits["drafts"], id: string, before: ModelsData, reply: ModelsData): Edits["drafts"] {
  const remaining = { ...drafts };
  delete remaining[id];
  if (!Object.keys(remaining).length || reply.modelsRev == null || reply.modelsSession !== before.modelsSession) return remaining;
  const previous = new Map(before.launchOverrides?.targets.map((t) => [editorId(t), t]));
  for (const target of reply.launchOverrides?.targets ?? []) {
    for (const role of roles) {
      const key = `${editorId(target)}:${role}`;
      const draft = remaining[key];
      if (!draft || draft.rev !== before.modelsRev || draft.session !== (before.modelsSession ?? null)) continue;
      const old = previous.get(editorId(target))?.[role];
      const next = target[role];
      if (old && old.saved === next.saved && (!old.saved || (old.personal && JSON.stringify(old.personal) === JSON.stringify(next.personal)))) {
        remaining[key] = { ...draft, rev: reply.modelsRev };
      }
    }
  }
  return remaining;
}

interface Message {
  id?: string;
  text: string;
  bad: boolean;
}

function Feedback({ message }: { message: Message | undefined }) {
  return (
    <p className={message?.bad ? "md-msg bad" : "md-msg"} aria-live="polite">
      {message?.text}
    </p>
  );
}

interface Props {
  onDirtyChange?: ((dirty: boolean) => void) | undefined;
  container: RefObject<HTMLDetailsElement | null>;
  data: ModelsData | null;
  keep: boolean;
  applied: (reply: unknown) => ModelsData | null;
}

function choice(value: LaunchChoice, data: ModelsData, compact = false) {
  const text = compact ? badgeSummary(value, data) : `${value.error || formatModelChoice(value, data)} · ${sourceLabel(value.source)}`;
  if (value.error || value.mode === "pool" || value.status !== "reserve") return text;
  let warn = "At reserve";
  if (!compact) {
    const note = reserveNote(value);
    if (note) warn = `At reserve: ${note}`;
    else if (value.reason) warn = `At reserve · ${value.reason}`;
  }
  return <LineText line={{ text, warn }} />;
}

function RoleEditor({
  target,
  role,
  data,
  draft,
  busy,
  message,
  edit,
  write,
}: {
  target: OverrideTarget;
  role: Role;
  data: ModelsData;
  draft: Draft | undefined;
  busy: boolean;
  message: Message | undefined;
  edit: (form: PickerForm) => void;
  write: (form: PickerForm | null) => void;
}) {
  const action = useRef<HTMLDivElement>(null);
  const submit = (value: PickerForm | null) => {
    action.current?.focus({ preventScroll: true });
    write(value);
  };
  const name = names[role];
  const { effective, saved, personal, inherited, checkedIn, profiles } = target[role];
  const initial = settle(data, configForm(effective));
  const form: PickerForm = draft?.form ?? (effective.error ? { ...initial, mode: "model", model: "", effort: "" } : initial);
  const problem = overrideProblem(data, form);
  const list = Array.isArray(personal);
  const checkedBelow = checkedIn && checkedIn.source === inherited.source;
  const canSave = !target.missing && target.editable;
  return (
    <fieldset className="md-role" disabled={busy || data.modelsRev == null}>
      <legend>{name}</legend>
      <p className={effective.error ? "md-msg bad" : "meta"}>
        {saved ? "Personal" : "Inherited"} · {!saved && checkedBelow && "Checked in (read-only) · "}
        {choice(effective, data)}
      </p>
      {saved && (
        <p className="meta">
          After clearing · {checkedBelow && "Checked in (read-only) · "}
          {choice(inherited, data)}
        </p>
      )}
      {checkedIn && !checkedBelow && <p className="meta">Checked in (read-only) · {choice(checkedIn, data)}</p>}
      {profiles.map((p) => (
        <p className={p.choice.error ? "md-msg bad" : "meta"} key={p.name}>
          Profile {p.name} ({sourceLabel(p.source)}) uses {choice(p.choice, data)} instead.
        </p>
      ))}
      {list && <p className="meta">This choice comes from a fallback list. Replace or clear it to remove the entire list for this role.</p>}
      {canSave && (
        <>
          <PickerFields data={data} group={`${name} override mode`} form={form} edit={(next) => edit(next(form))} />
          {problem && <p className="md-msg bad">{problem}</p>}
        </>
      )}
      {target.editable && (canSave || saved) && (
        <div className="md-acts" ref={action} tabIndex={-1}>
          {canSave && (
            <button type="button" className="pbtn go" disabled={!!problem || (list && !draft)} onClick={() => submit(form)}>
              {list ? `Replace ${role} list` : `Save ${role}`}
            </button>
          )}
          {saved && (
            <button type="button" className="pbtn" onClick={() => submit(null)}>
              Clear {role}
              {list ? " list" : ""}
            </button>
          )}
        </div>
      )}
      <Feedback message={message} />
    </fieldset>
  );
}

export function LaunchOverrides({ data, keep, applied, container, onDirtyChange }: Props) {
  const store = useBoardStore();
  const [back] = useState(() => stashTake<Edits>(stash));
  const [open, setOpen] = useState<string | null>(back?.open ?? null);
  const [drafts, setDrafts] = useState<Edits["drafts"]>(back?.drafts ?? {});
  const [busy, setBusy] = useState(false);
  const summary = useRef<HTMLElement>(null);
  const [message, setMessage] = useState<Message>({ bad: false, text: back ? "Unsaved. Kept from before you signed in." : "" });
  const dirty = Object.keys(drafts).length > 0;
  useEffect(() => {
    onDirtyChange?.(dirty);
    return () => onDirtyChange?.(false);
  }, [dirty, onDirtyChange]);
  useAuthStash(stash, () => (keep && dirty ? { open, drafts } : null));
  if (!data?.launchOverrides) return null;
  const loaded = data;
  const { targets, problems } = data.launchOverrides;
  const flagged = new Set(targets.filter((target) =>
    target.problems.length > 0 || roles.some((role) => {
      const id = `${editorId(target)}:${role}`;
      const { effective, profiles } = target[role];
      return effective.error || profiles.some((p) => p.choice.error)
        || (message.bad && message.id === id) || (drafts[id] && overrideProblem(data, drafts[id].form));
    }),
  ));
  const hasErrors = problems.length > 0 || message.bad || flagged.size > 0;
  const rev = data.modelsRev;
  const session = data.modelsSession ?? null;
  const active = targets.find((t) => editorId(t) === open);
  const inline = active && roles.some((role) => message.id === `${editorId(active)}:${role}`);
  const labels = new Map(targets.filter((t) => t.kind === "project").map((t) => [t.key, t.label]));

  async function write(target: OverrideTarget, role: Role, form: PickerForm | null) {
    if (busy || rev == null) return;
    const id = `${editorId(target)}:${role}`;
    const at = drafts[id] ?? { rev, session };
    const { key, kind, label } = target;
    const api = store.settings;
    setBusy(true);
    setMessage({ id, bad: false, text: form ? "Saving..." : "Clearing..." });
    try {
      const reply = form
        ? await (kind === "repo" ? api.putRepoModel : api.putProjectModel)(role, key, savePayload(form), at.rev, at.session)
        : await (kind === "repo" ? api.clearRepoModel : api.clearProjectModel)(role, key, at.rev, at.session);
      applied(reply);
      setDrafts(afterWrite(drafts, id, loaded, reply));
      const remains = reply.launchOverrides?.targets.some((t) => editorId(t) === editorId(target));
      if (!remains) {
        setOpen(null);
        summary.current?.focus();
      }
      setMessage({ ...(remains ? { id } : {}), bad: false, text: `${names[role]} ${form ? "saved" : "cleared"} for ${label}.` });
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        await store.refreshModels();
        const latest = store.getState().models;
        const fresh = latest.data;
        const freshRev = !latest.error && !latest.loading ? fresh?.modelsRev : null;
        const draft = drafts[id];
        if (draft && freshRev != null) setDrafts({ ...drafts, [id]: { ...draft, rev: freshRev, session: fresh?.modelsSession ?? null } });
        setMessage({
          id,
          bad: true,
          text: `${label} changed since Settings loaded it. ${freshRev != null ? "Review the current choices and try again." : "Could not reload. Try again."}`,
        });
      } else {
        setMessage({ id, bad: true, text: e instanceof Error ? e.message : String(e) });
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <details ref={container} id="launch-overrides" className="md-targets conf-inset" open={!!back}>
      <SectionSummary ref={summary} id="launch-overrides-h" title="Repository and project overrides">
        {targets.filter((t) => t.overridden).length} of {targets.length} configured
        {hasErrors && <span className="conf-flag">Needs attention</span>}
        {busy ? <span>Saving…</span> : dirty && <span className="md-pending">Unsaved</span>}
      </SectionSummary>
      <p className="meta">A project overrides its repository, which overrides the defaults below. A profile can replace either choice. A one-time choice wins for that launch. Repository previews exclude project choices.</p>
      {!inline && <Feedback message={message} />}
      {problems.map((p) => (
        <p className="md-msg bad" key={p}>
          {plain(p)}
        </p>
      ))}
      {!targets.length && <p className="meta">No repositories or projects available.</p>}
      {targets.map((target) => {
        const row = editorId(target);
        const expanded = open === row;
        const sample = target.projects.length > 1 && target.projects.find((p) => labels.has(p.id));
        return (
          <div className="md-target" key={row}>
            <button type="button" className="md-pair" data-target={target.id} aria-expanded={expanded} disabled={busy} onClick={() => setOpen(expanded ? null : row)}>
              <span>
                <strong>{target.label}</strong>{" "}
                <small>
                  {target.kind === "repo" ? "Repository" : target.missing ? "Missing project" : "Project"}
                  {sample && ` · Preview for ${labels.get(sample.id)}`}
                </small>
                {flagged.has(target) && <small className="bad">Needs attention</small>}
              </span>
              {roles.map((role) => {
                const { effective, saved } = target[role];
                return (
                  <span key={role} className={effective.error ? "bad" : ""}>
                    <small>
                      {names[role]} · {drafts[`${row}:${role}`] ? "Unsaved" : saved ? "Personal" : "Inherited"}
                    </small>
                    {choice(effective, data, true)}
                  </span>
                );
              })}
              <span className="md-toggle">{expanded ? "Close" : target.editable ? "Edit" : "View"}</span>
            </button>
            {expanded && (
              <>
                <p className="meta">
                  {target.kind === "repo"
                    ? `Applies across worktrees. ${target.projects.map((p) => labels.get(p.id) ?? p.title).join(", ")}`
                    : target.missing
                      ? "T3 no longer lists this project. You can clear its saved choices."
                      : `Only this project · ${target.key} · ${target.repo ?? "no origin"}`}
                </p>
                {sample && <p className="meta">Other worktrees can inherit different choices after clearing.</p>}
                {!target.editable && <p className="meta">This target is read-only.</p>}
                {target.problems.map((p) => (
                  <p className="md-msg bad" key={p}>
                    {plain(p)}
                  </p>
                ))}
                <div className="md-roles">
                  {roles.map((role) => {
                    const id = `${row}:${role}`;
                    const draft = drafts[id];
                    return (
                      <RoleEditor
                        key={role}
                        target={target}
                        role={role}
                        data={data}
                        draft={draft}
                        busy={busy}
                        message={message.id === id ? message : undefined}
                        edit={(form) => {
                          if (rev == null) return;
                          setDrafts({ ...drafts, [id]: { rev, session, ...draft, form } });
                          setMessage({ bad: false, text: "" });
                        }}
                        write={(form) => void write(target, role, form)}
                      />
                    );
                  })}
                </div>
              </>
            )}
          </div>
        );
      })}
    </details>
  );
}
