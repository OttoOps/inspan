import { useContext, useEffect, useId, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import { FLOW_FORGE } from "../forge";
import { FIELD_KEY, useEdits, type FieldAsk } from "../graph/edits";
import { edgeActs, edgeTuple } from "../graph/model";
import { usePaneMemory } from "../panes/memory";
import { edgeLabel } from "../panes/queue";
import { useBoard } from "../store/react";
import { Btn, GoneContext } from "./parts";

const hasTrackLabel = (n: GraphNode) => n.labels.some((l) => /^track:/i.test(l) && l.slice(6).trim().length > 0);

function Act({ label, title, busy, act, from, to, kind, writes, onClick, children }: { label: string; title: string; busy: boolean; act: string; from: string; to: string; kind: string; writes?: "github" | "board"; onClick: () => void; children: ReactNode }) {
  const gone = useContext(GoneContext);
  const off = gone || busy;
  return (
    <button
      type="button"
      className={`insp-act insp-act-${act}`}
      aria-label={label}
      title={title}
      aria-disabled={off || undefined}
      data-edge-act={act}
      data-from={from}
      data-to={to}
      data-kind={kind}
      data-writes={writes}
      onClick={() => {
        if (!off) onClick();
      }}
    >
      {children}
    </button>
  );
}

export function EdgeActs({ n, rowKey, otherId, src, label, say }: { n: GraphNode; rowKey: string; otherId: string; src: string; label: string; say: (s: string) => void }) {
  const edits = useEdits();
  const v = useBoard((s) => s.flow.data);
  const nodes = v?.graph?.nodes;
  const live = (id: string) => !!nodes?.find((x) => x.id === id)?.ticket;
  const acts = edgeActs(edgeTuple(n.id, rowKey, otherId, live), src, label, (id) => edgeLabel(v, id));
  if (!acts.length) return null;
  return (
    <span className="insp-edge-acts">
      {acts.map((a) => (
        <Act
          key={a.act}
          label={a.name}
          title={a.hint}
          busy={edits.busy}
          act={a.act}
          from={a.tup.from}
          to={a.tup.to}
          kind={a.tup.kind}
          writes={a.github ? "github" : "board"}
          onClick={() => {
            if (a.review) return edits.setConfirm({ nodeId: n.id, from: a.tup.from, to: a.tup.to });
            void edits.edge(n.id, { action: a.act, from: a.tup.from, to: a.tup.to, kind: a.tup.kind }).then((r) => r.said && say(r.said));
          }}
        >
          {a.text}
        </Act>
      ))}
    </span>
  );
}

function Busy({ busy, quiet, kind, label, onClick, children }: { busy: boolean; quiet?: boolean; kind: string; label?: string; onClick?: () => void; children: ReactNode }) {
  const gone = useContext(GoneContext);
  const off = gone || busy;
  return (
    <button
      type={onClick ? "button" : "submit"}
      className={`insp-btn insp-sm${quiet ? " insp-quiet" : ""}`}
      data-edit-btn={kind}
      aria-label={label}
      aria-disabled={off || undefined}
      onClick={(e) => {
        if (off) return e.preventDefault();
        onClick?.();
      }}
    >
      {children}
    </button>
  );
}

export function OptInSwitch({ n, say }: { n: GraphNode; say: (s: string) => void }) {
  const edits = useEdits();
  const gone = useContext(GoneContext);
  const id = useId();
  const o = n.optIn;
  if (!o) return null;
  const fb = edits.optInFeedback?.nodeId === n.id ? edits.optInFeedback : null;
  const reason = o.locked ? `${o.locked}.` : o.on && !o.inFlow ? "Labelled for flow, but another flow rule keeps it out." : "";
  return (
    <div className="insp-optin">
      <label className="insp-optin-row" htmlFor={`${id}-sw`}>
        <input
          type="checkbox"
          role="switch"
          id={`${id}-sw`}
          data-optin=""
          checked={o.on}
          disabled={!!o.locked || edits.busy || gone}
          aria-describedby={`${id}-why ${id}-msg`}
          aria-invalid={fb && !fb.ok ? true : undefined}
          onChange={(e) => void edits.optIn(n.id, e.target.checked).then((r) => r.said && say(r.said))}
        />
        <span>In flow</span>
      </label>
      <p className="insp-optin-why" id={`${id}-why`} hidden={!reason}>
        {reason}
      </p>
      <div className="insp-edit-msg" id={`${id}-msg`} role="status" hidden={!fb} data-tone={fb ? (fb.ok ? "ok" : "err") : undefined}>
        {fb?.text}
      </div>
    </div>
  );
}

export function DepEdit({
  n,
  say,
  open: controlledOpen,
  onOpenChange,
  hideToggle = false,
}: {
  n: GraphNode;
  say: (s: string) => void;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  hideToggle?: boolean;
}) {
  const edits = useEdits();
  const v = useBoard((s) => s.flow.data);
  const uid = useId();
  const box = useRef<HTMLDivElement>(null);
  const [field, setField] = usePaneMemory<FieldAsk | null>(FIELD_KEY, null);
  const [expanded, setExpanded] = useState(false);
  const isControlled = controlledOpen !== undefined;
  const open = (isControlled ? controlledOpen : expanded) || field?.nodeId === n.id;
  const setOpen = (next: boolean) => {
    if (isControlled) onOpenChange?.(next);
    else setExpanded(next);
  };
  const explicit = hasTrackLabel(n);
  const [blocker, setBlocker] = useState("");
  const [parent, setParent] = useState("");
  const [track, setTrack] = useState(explicit ? n.track : "");
  const [prio, setPrio] = useState(n.priority ?? "");
  const [seen, setSeen] = useState({ id: n.id, track: n.track, priority: n.priority });
  const edges = v?.graph?.edges;
  const all = v?.graph?.nodes;
  const busy = edits.busy;

  if (seen.id !== n.id || seen.track !== n.track || seen.priority !== n.priority) {
    if (seen.id !== n.id) {
      setBlocker("");
      setParent("");
    }
    setTrack(explicit ? n.track : "");
    setPrio(n.priority ?? "");
    setSeen({ id: n.id, track: n.track, priority: n.priority });
  }

  const { clear } = edits;
  useEffect(() => clear(n.id), [clear, n.id]);

  useEffect(() => {
    if (!field || field.nodeId !== n.id) return;
    if (isControlled) onOpenChange?.(true);
    else setExpanded(true);
    setField(null);
    requestAnimationFrame(() => box.current?.querySelector<HTMLElement>(`[data-edit="${field.field}"]`)?.focus());
  }, [field, n.id, setField, isControlled, onOpenChange]);

  const opts = useMemo(() => {
    const issues: { id: string; text: string }[] = [];
    const tracks = new Set<string>();
    for (const x of all ?? []) {
      if (x.id !== n.id && x.repo && typeof x.number === "number") issues.push({ id: x.id, text: `${x.label || x.id}${x.title ? `: ${x.title}` : ""}` });
      if (x.trackBy === "label" && x.track) tracks.add(x.track);
    }
    return { issues, tracks: [...tracks].sort() };
  }, [all, n.id]);

  const nativeParent = n.parent && !(edges ?? []).some((e) => e.kind === "parent" && e.from === n.id && e.to === n.parent && e.source && e.source !== "github") ? n.parent : null;
  const pc = edits.confirm?.nodeId === n.id ? edits.confirm : null;
  const shownReview = useRef(pc);
  const flipping = useRef(false);
  useEffect(() => {
    if (pc && pc !== shownReview.current && !flipping.current) box.current?.querySelector<HTMLElement>("[data-review]")?.focus();
    shownReview.current = pc;
    flipping.current = false;
  }, [pc]);
  const fb = !pc && edits.feedback?.nodeId === n.id ? edits.feedback : null;
  const low = n.id.toLowerCase();
  const dismissed = (v?.graph?.dismissedEdges ?? []).filter((e) => e.from.toLowerCase() === low || e.to.toLowerCase() === low);
  const label = (id: string) => edgeLabel(v, id);
  const announce = (r: { said: string }) => {
    if (r.said) say(r.said);
  };

  const submit = (fn: () => void) => (e: FormEvent) => {
    e.preventDefault();
    if (!busy) fn();
  };
  const row = (id: "blocker" | "parent" | "track", name: string, placeholder: string, list: string, value: string, set: (s: string) => void, go: string, extra?: ReactNode, onGo?: () => void) => (
    <form className="insp-edit-row" data-edit-form={id} onSubmit={submit(() => onGo?.())}>
      <label htmlFor={`${uid}-${id}`}>{name}</label>
      <span className="insp-edit-ctl">
        <input type="text" id={`${uid}-${id}`} data-edit={id} placeholder={placeholder} list={list} autoComplete="off" value={value} onChange={(e) => set(e.target.value)} />
        <Busy busy={busy} kind={id}>
          {go}
        </Busy>
        {extra}
      </span>
    </form>
  );

  return (
    <div className="insp-edit" ref={box}>
      <datalist id={`${uid}-issues`}>
        {opts.issues.map((o) => (
          <option key={o.id} value={o.id}>
            {o.text}
          </option>
        ))}
      </datalist>
      <datalist id={`${uid}-tracks`}>
        {opts.tracks.map((t) => (
          <option key={t} value={t} />
        ))}
      </datalist>
      {hideToggle ? null : (
        <Btn className="insp-tog insp-edit-toggle" expanded={open} controls={`${uid}-fields`} onClick={() => setOpen(!open)}>
          Edit blockers, parent, track &amp; priority
        </Btn>
      )}
      <div id={`${uid}-fields`} className="insp-edit-fields" hidden={!open}>
        {row("blocker", "Add blocker", "#42 or owner/repo#42", `${uid}-issues`, blocker, setBlocker, "Add", null, () => {
          const val = blocker.trim();
          if (!val) return;
          void edits.edge(n.id, { action: "add", from: n.id, to: val, kind: "blockedBy" }).then((r) => {
            announce(r);
            if (r.res?.ok) setBlocker("");
          });
        })}
        {row(
          "parent",
          "Parent",
          "#10 or owner/repo#10",
          `${uid}-issues`,
          parent,
          setParent,
          "Set",
          nativeParent ? (
            <Busy busy={busy} quiet kind="parent-clear" label={`Clear parent ${label(nativeParent)}`} onClick={() => void edits.edge(n.id, { action: "remove", from: n.id, to: nativeParent, kind: "parent" }).then(announce)}>
              Clear
            </Busy>
          ) : null,
          () => {
            const val = parent.trim();
            if (!val) return;
            void edits.edge(n.id, { action: "add", from: n.id, to: val, kind: "parent" }).then((r) => {
              announce(r);
              if (r.res?.ok) setParent("");
            });
          },
        )}
        {row(
          "track",
          "Track",
          "track slug",
          `${uid}-tracks`,
          track,
          setTrack,
          "Save",
          explicit ? (
            <Busy busy={busy} quiet kind="track-clear" label="Clear track" onClick={() => void edits.issue(n.id, { issue: n.id, track: null }).then(announce)}>
              Clear
            </Busy>
          ) : null,
          () => void edits.issue(n.id, { issue: n.id, track: track.trim() || null }).then(announce),
        )}
        <form className="insp-edit-row" data-edit-form="priority" onSubmit={submit(() => void edits.issue(n.id, { issue: n.id, priority: prio || null }).then(announce))}>
          <label htmlFor={`${uid}-priority`}>Priority</label>
          <span className="insp-edit-ctl">
            <select id={`${uid}-priority`} data-edit="priority" value={prio} disabled={busy} onChange={(e) => setPrio(e.target.value)}>
              <option value="">None</option>
              <option value="high">high</option>
              <option value="medium">medium</option>
              <option value="low">low</option>
            </select>
            <Busy busy={busy} kind="priority">
              Save
            </Busy>
            {n.priority ? (
              <Busy busy={busy} quiet kind="priority-clear" label="Clear priority" onClick={() => void edits.issue(n.id, { issue: n.id, priority: null }).then(announce)}>
                Clear
              </Busy>
            ) : null}
          </span>
        </form>
      </div>
      <div className="insp-edit-msg" role="status" hidden={!pc && !fb} data-tone={pc ? "ok" : fb ? (fb.ok ? "ok" : "err") : undefined}>
        {pc ? (
          <>
            <span data-review="" tabIndex={-1}>{`Confirm fileConflict: ${pc.from} blocked by ${pc.to}`}</span>
            <Busy busy={busy} kind="confirm-fc" onClick={() => void edits.edge(n.id, { action: "confirm", from: pc.from, to: pc.to, kind: "fileConflict" }).then(announce)}>
              {`Confirm on ${FLOW_FORGE.name}`}
            </Busy>
            <Busy busy={busy} quiet kind="flip-fc" onClick={() => {
                flipping.current = true;
                edits.setConfirm({ ...pc, from: pc.to, to: pc.from });
              }}>
              Flip
            </Busy>
            <Busy busy={false} quiet kind="cancel-fc" onClick={() => edits.setConfirm(null)}>
              Cancel
            </Busy>
          </>
        ) : fb ? (
          <>
            <span>{fb.text}</span>
            {fb.retry ? (
              <Busy busy={busy} kind="replace-parent" onClick={() => fb.retry && void edits.edge(n.id, fb.retry).then(announce)}>
                Replace parent
              </Busy>
            ) : null}
          </>
        ) : null}
      </div>
      {dismissed.length ? (
        <div className="insp-dismissed">
          <span className="insp-dismissed-h">Dismissed edges</span>
          <ul>
            {dismissed.map((e) => (
              <li key={`${e.kind}:${e.from}:${e.to}`}>
                <span>{`${e.kind} ${label(e.from.toLowerCase() === low ? e.to : e.from)}`}</span>
                <Act label={`Restore (board only): ${e.kind} link with ${label(e.from.toLowerCase() === low ? e.to : e.from)}`} title={`Board only: ${FLOW_FORGE.name} is not changed.`} busy={busy} act="restore" from={e.from} to={e.to} kind={e.kind} writes="board" onClick={() => void edits.edge(n.id, { action: "restore", from: e.from, to: e.to, kind: e.kind }).then(announce)}>
                  Restore (board only)
                </Act>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
