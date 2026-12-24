import { Fragment, useContext, useId, useRef, useState, useEffect, type ReactNode } from "react";
import type { IssueLaunchConfirm, IssueStep } from "../api/board";
import type { GraphNode } from "../api/generated/GraphNode";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { StaleReason } from "../api/generated/StaleReason";
import { onForge } from "../forge";
import { useOpenRun } from "../graph/RunDialog";
import { useTraceOnGraph } from "../graph/trace";
import { Icon } from "../layout/icons";
import { TaskTitle } from "../layout/TaskTitle";
import { Journey } from "../panes/Journey";
import { Glyph, Mark } from "../panes/Mark";
import { Markdown } from "../panes/Markdown";
import { cutShort, mdBlocks } from "../panes/markdown";
import { age, refKey, safeUrl, shortRef } from "../panes/needs";
import { actKey, coverOf, coverPr, coversOf } from "../panes/newIssues";
import { labelsOn } from "../panes/sortedTriage";
import { CoverBadge, RouteAct } from "../panes/NewIssues";
import { openPrMeta, prLinkLabel } from "../panes/queue";
import { titleOf, type Ticket } from "../panes/tickets";
import { ReportGlyph, SimilarGlyph, SlotCells } from "../panes/TriageGlyphs";
import { overlapWord, reasonTooltip } from "../panes/triageJudge";
import { DepEdit, EdgeActs, OptInSwitch } from "./DepEdit";
import {
  blockedOpenPrs,
  blockerProgressOf,
  BODY_TITLE,
  depsOf,
  downRows,
  flowMode,
  graphState,
  graphTarget,
  isPendingNode,
  issueNextStep,
  reportInsights,
  type BlockerProgress,
  type Ctx,
  type DepEntry,
  type Down,
  type Suggested,
} from "./model";
import { Btn, ExtLink, GoneContext, Sec, T3Link } from "./parts";
import { FlowArrow } from "./StoryTrack";

export interface PanelEnv {
  uid: string;
  ctx: Ctx;
  go(target: import("../panes/inspect").InspectTarget): void;
  issue(i: NewIssueView, step: IssueStep, said: string, confirm?: IssueLaunchConfirm): void;
  issueBusy: readonly string[];
  say(text: string): void;
}

const HOLD_WORD = { holds: "Holds this issue", waits: "Waits on this issue" } as const;
const HOLD_TITLE = {
  holds: "File-conflict serialization is on and the other ticket is running, so this issue waits until it finishes.",
  waits: "File-conflict serialization is on and this issue's ticket is running, so the other issue waits until it finishes.",
} as const;

const plural = (k: number, one: string) => `${k} ${k === 1 ? one : `${one}s`}`;

function Age({ iso, local, now }: { iso: string | null | undefined; local?: string | null; now: number }) {
  const text = iso && Date.parse(iso) ? age(iso, now) : (local ?? "");
  return text ? (
    <span className="num" title={iso ?? local ?? undefined}>
      {text}
    </span>
  ) : null;
}

function Meta({ parts }: { parts: ReactNode[] }) {
  const list = parts.filter((p) => p !== null && p !== undefined && p !== "" && p !== false);
  if (!list.length) return null;
  return (
    <p className="insp-meta">
      {list.map((p, i) => (
        <span key={i}>
          {i ? " · " : ""}
          {p}
        </span>
      ))}
    </p>
  );
}

function Tog({ open, set, controls, label, children }: { open: boolean; set: (v: boolean) => void; controls: string; label?: string; children: ReactNode }) {
  return (
    <button type="button" className="insp-tog" aria-expanded={open} aria-controls={controls} aria-label={label} onClick={() => set(!open)}>
      {children}
    </button>
  );
}

function Items({ e }: { e: DepEntry }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  if (!e.items.length) return null;
  return (
    <>
      <Tog open={open} set={setOpen} controls={id} label={`${open ? "Hide" : "Show"} ${plural(e.items.length, e.noun)} shared with ${e.label}`}>
        {plural(e.items.length, e.noun)}
      </Tog>
      <span id={id} className="insp-detail" hidden={!open}>
        {open ? e.items.join(", ") : null}
      </span>
    </>
  );
}

function DepItem({ n, e, env, showActs }: { n: GraphNode; e: DepEntry; env: PanelEnv; showActs: boolean }) {
  return (
    <>
      {e.why ? <span className="insp-why">{e.why}</span> : null}
      {e.node ? (
        <Btn
          className="insp-link insp-depbtn"
          label={`Inspect ${e.label}${e.title ? `: ${e.title}` : ""}${e.state ? `, ${e.state[1]}` : ""}`}
          title={e.title ? `${e.label}: ${e.title}` : e.label}
          onClick={() => env.go(graphTarget(e.node as GraphNode, env.ctx))}
        >
          <span className="insp-chip">{e.label}</span>
        </Btn>
      ) : (
        <span className="insp-chip insp-gone-dep" title={e.label}>
          {e.label}
        </span>
      )}
      {e.state ? <Mark state={e.state[0]} word={e.state[1]} pill /> : null}
      {!showActs && e.title && (e.act === "parent" || e.act === "blockedBy") ? <span className="insp-dep-title">{e.title}</span> : null}
      {e.hold ? (
        <span className="insp-hold" data-hold={e.hold} title={HOLD_TITLE[e.hold]}>
          {HOLD_WORD[e.hold]}
        </span>
      ) : null}
      {e.tag ? (
        <span className="insp-tag" title={BODY_TITLE}>
          {e.tag}
        </span>
      ) : null}
      {e.detail ? (
        <span className="insp-detail" title={e.detail}>
          {e.detail}
        </span>
      ) : null}
      <Items e={e} />
      {showActs ? <EdgeActs n={n} rowKey={e.act} otherId={e.id} src={e.src} label={e.label} say={env.say} /> : null}
    </>
  );
}

function SugList({ n, list, env }: { n: GraphNode; list: readonly DepEntry[]; env: PanelEnv }) {
  return (
    <ul className="insp-sug-list">
      {list.map((e) => (
        <li key={`${e.act}|${e.id}`} data-dep={e.act}>
          <DepItem n={n} e={e} env={env} showActs />
        </li>
      ))}
    </ul>
  );
}

function SuggestedLinks({ n, s, env }: { n: GraphNode; s: Suggested; env: PanelEnv }) {
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const [hub, setHub] = useState(false);
  const id = useId();
  if (!s.total) return null;
  return (
    <div className="insp-sug" data-sug="">
      <Tog open={open} set={setOpen} controls={`${id}-body`}>
        {`Suggested links (${s.total})`}
      </Tog>
      <div id={`${id}-body`} className="insp-sug-body" role="group" aria-label={`Suggested links, ${plural(s.total, "link")}`} hidden={!open}>
        {open ? (
          <>
            <p className="insp-meta">{s.said}</p>
            {s.shown.length ? <SugList n={n} list={s.shown} env={env} /> : null}
            {s.rest.length ? (
              <>
                <Tog open={all} set={setAll} controls={`${id}-rest`}>
                  {`${all ? "Hide" : "Show"} ${plural(s.rest.length, "more link")}`}
                </Tog>
                <div id={`${id}-rest`} hidden={!all}>
                  {all ? <SugList n={n} list={s.rest} env={env} /> : null}
                </div>
              </>
            ) : null}
            {s.hub ? (
              <>
                <Tog open={hub} set={setHub} controls={`${id}-hub`}>
                  {`Shares ${plural(s.hub.files.length, "common file")} with ${plural(s.hub.list.length, "issue")}`}
                </Tog>
                <div id={`${id}-hub`} hidden={!hub}>
                  {hub ? (
                    <>
                      <p className="insp-detail">{s.hub.files.join(", ")}</p>
                      <SugList n={n} list={s.hub.list} env={env} />
                    </>
                  ) : null}
                </div>
              </>
            ) : null}
          </>
        ) : null}
      </div>
    </div>
  );
}

const WHY_TITLE: Readonly<Record<NewIssueView["disposition"], string>> = {
  triage: "Why it waits",
  routed: "Where its work is",
  closed: "Closed",
  dismissed: "Dismissed",
};

const NONE: ReadonlySet<string> = new Set();

export function LinksAndSettings({
  n,
  env,
  showOptIn = true,
  shownAbove = NONE,
  hideTrace = false,
  editing: extEditing,
  onEditingChange,
}: {
  n: GraphNode;
  env: PanelEnv;
  showOptIn?: boolean;
  shownAbove?: ReadonlySet<string>;
  hideTrace?: boolean;
  editing?: boolean;
  onEditingChange?: (v: boolean) => void;
}) {
  const [localEdit, setLocalEdit] = useState(false);
  const editing = extEditing !== undefined ? extEditing : localEdit;
  const setEditing = onEditingChange ?? setLocalEdit;
  const uid = useId();
  const deps = depsOf(n, env.ctx);
  const down = downRows(n, env.ctx);
  const canEdit = !!(n.repo && typeof n.number === "number" && (env.ctx.fx.view?.graph?.nodes.length ?? 0) > 0);

  const unlocksRow = deps.rows.find((r) => r.key === "unlocks") ?? null;
  const unlockEntryById = new Map((unlocksRow?.list ?? []).map((e) => [e.id.toLowerCase(), e]));
  const above = (key: string, id: string) => (key === "blockedBy" || key === "fileConflict") && shownAbove.has(refKey(id));
  const rows = deps.rows
    .filter((r) => r.key !== "unlocks" || !down.length)
    .map((r) => ({ ...r, list: r.list.filter((e) => !above(r.key, e.id)) }))
    .filter((r) => r.list.length || r.more);

  const hasLinks = down.length > 0 || rows.length > 0 || deps.warnings.length > 0 || deps.suggested.total > 0;
  const directCount = down.filter((d) => d.direct).length;
  const furtherCount = down.length - directCount;
  const impactCount = down.length
    ? furtherCount > 0
      ? `${directCount} direct · ${down.length} total`
      : `${directCount} direct`
    : undefined;
  const inGraph = !hideTrace && !n.id.startsWith("pending:") && !n.id.startsWith("t:");

  const opt = showOptIn ? n.optIn : null;
  const optWarning = opt?.locked ? `${opt.locked}.` : opt?.on && !opt.inFlow ? "Labelled for flow, but another flow rule keeps it out." : "";
  const settingsBits = [
    opt ? (opt.on ? (opt.inFlow ? "In flow" : "Out of flow") : "Not in flow") : "",
    deps.lane.replace(/\.$/, ""),
    !deps.rows.length && !down.length && !shownAbove.size ? "No dependencies" : "",
  ].filter(Boolean);
  const settingsSaid = settingsBits.join(" · ") || "Flow & links";
  const editable = canEdit || !!opt;

  return (
    <div className="insp-links-wrap">
      {hasLinks ? (
        <section className="insp-sec" aria-labelledby={`${env.uid}-deps`} data-sec="deps">
          <div className="insp-sec-bar">
            <h3 id={`${env.uid}-deps`}>
              <span>Links &amp; impact</span>
              {impactCount ? <span className="num">{impactCount}</span> : null}
            </h3>
            {inGraph ? <TraceBtn id={n.id} quiet /> : null}
          </div>
          {deps.warnings.length ? (
            <div className="insp-warns" role="status">
              <ul>
                {deps.warnings.map((w, i) => (
                  <li key={i} data-kind={w.kind}>
                    {w.message}
                  </li>
                ))}
              </ul>
            </div>
          ) : null}

          <div className="insp-deps">
            {down.length ? (
              <div className="insp-dep insp-dep-unlocks" data-dep="unlocks" role="group" aria-label={`Unlocks, ${plural(down.length, "issue")}`}>
                <span className="insp-dep-k">
                  <FlowArrow dir="out" />
                  <span>Unlocks</span>
                </span>
                <ul className="insp-unlock-list">
                  {down.map((d: Down) => {
                    const entry = unlockEntryById.get(d.id.toLowerCase());
                    const st = d.node ? graphState(d.node, env.ctx) : null;
                    return (
                      <li key={d.id} className="insp-unlock-li">
                        <span className="insp-unlock-main">
                          {d.node ? (
                            <Btn
                              className="insp-link insp-depbtn"
                              label={`Inspect ${shortRef(d.id)}${d.node.title ? `: ${d.node.title}` : ""}${st ? `, ${st[1]}` : ""}`}
                              onClick={() => env.go(graphTarget(d.node as GraphNode, env.ctx))}
                            >
                              <span className="insp-chip">{shortRef(d.id)}</span>
                            </Btn>
                          ) : (
                            <span className="insp-chip insp-gone-dep">{shortRef(d.id)}</span>
                          )}
                          {st ? <Mark state={st[0]} word={st[1]} pill /> : null}
                          {d.node?.title ? <span className="insp-dep-title">{d.node.title}</span> : null}
                        </span>
                        <span className="insp-unlock-meta">
                          <span className="insp-unlock-how">{d.direct ? "Direct" : d.via ? `via ${shortRef(d.via)}` : "Transitive"}</span>
                          {d.repo ? <span className="insp-ztag insp-x">{`cross-repo ${d.repo}`}</span> : null}
                          {d.init ? <span className="insp-ztag">{d.init}</span> : null}
                          {entry?.tag ? (
                            <span className="insp-tag" title={BODY_TITLE}>
                              {entry.tag}
                            </span>
                          ) : null}
                          {editing && entry ? <EdgeActs n={n} rowKey="unlocks" otherId={entry.id} src={entry.src} label={entry.label} say={env.say} /> : null}
                        </span>
                      </li>
                    );
                  })}
                </ul>
              </div>
            ) : null}

            {rows.map((r) => (
              <div key={r.key} className="insp-dep" data-dep={r.key} role="group" aria-label={`${r.name}, ${plural(r.list.length, "issue")}`}>
                <span className="insp-dep-k">
                  {r.key === "blockedBy" || r.key === "parent" || r.key === "prStack" || r.key === "fileConflict" ? (
                    <FlowArrow dir="in" />
                  ) : (
                    <FlowArrow dir="out" />
                  )}
                  <span>{r.name}</span>
                </span>
                <ul>
                  {r.list.map((e) => (
                    <li key={`${e.id}|${e.detail}`}>
                      <DepItem n={n} e={e} env={env} showActs={editing} />
                    </li>
                  ))}
                  {r.more && deps.moreUrl ? (
                    <li>
                      <ExtLink href={deps.moreUrl}>{`and more ${onForge(deps.moreUrl)}`}</ExtLink>
                    </li>
                  ) : null}
                </ul>
              </div>
            ))}

            <SuggestedLinks key={n.id} n={n} s={deps.suggested} env={env} />
          </div>
        </section>
      ) : null}

      {editable || settingsBits.length ? (
        <div className="insp-settings-bar" data-open={editing ? "" : undefined}>
          <div className="insp-settings-head">
            <span className="insp-settings-sum" title={settingsSaid}>
              {settingsSaid}
            </span>
            <span className="insp-settings-acts">
              {!hasLinks && inGraph ? <TraceBtn id={n.id} quiet /> : null}
              {editable ? (
                <Btn
                  className="insp-btn insp-quiet insp-settings-tog"
                  expanded={editing}
                  controls={`${uid}-settings`}
                  label="Edit flow, links, track and priority"
                  onClick={() => setEditing(!editing)}
                >
                  <span>{editing ? "Done" : "Edit settings"}</span>
                  <span className="insp-stop-chev" aria-hidden="true">
                    <Icon name="chevron" small />
                  </span>
                </Btn>
              ) : null}
            </span>
          </div>
          {optWarning && !editing ? <p className="insp-settings-warn">{optWarning}</p> : null}
          <div id={`${uid}-settings`} className="insp-fold" data-open={editing ? "" : undefined} inert={!editing}>
            <div className="insp-fold-in">
              <div className="insp-settings-body">
                {showOptIn ? <OptInSwitch n={n} say={env.say} /> : null}
              </div>
            </div>
          </div>
          {canEdit ? (
            <div className="insp-settings-edit">
              <DepEdit key={n.id} n={n} say={env.say} open={editing} onOpenChange={setEditing} hideToggle />
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

export function RunBtn({ epic, label }: { epic: string; label: string }) {
  const openRun = useOpenRun();
  const gone = useContext(GoneContext);
  return (
    <button
      type="button"
      className="insp-btn"
      aria-label={`Launch epic ${label} as a flow run`}
      aria-disabled={gone || undefined}
      onClick={(e) => {
        if (!gone) openRun({ kind: "epic", epic }, e.currentTarget);
      }}
    >
      Launch epic…
    </button>
  );
}

export function TraceBtn({ id, quiet = false }: { id: string; quiet?: boolean }) {
  const trace = useTraceOnGraph();
  return (
    <Btn className={quiet ? "insp-btn insp-quiet" : "insp-btn"} label={`Trace ${shortRef(id)} on the dependency graph`} onClick={() => trace(id)}>
      Trace on Graph
    </Btn>
  );
}

function BlockerCard({ b, n, srcOf, env, editing }: { b: BlockerProgress; n: GraphNode; srcOf(act: string): string; env: PanelEnv; editing: boolean }) {
  const [showFiles, setShowFiles] = useState(false);
  const filesId = useId();
  const live = b.live;
  return (
    <li className="insp-blk-card" data-tone={live?.tone ?? b.state[0]}>
      <div className="insp-blk-top">
        {b.node ? (
          <Btn
            className="insp-link insp-depbtn"
            label={`Inspect ${b.label}${b.title ? `: ${b.title}` : ""}, ${b.state[1]}`}
            onClick={() => env.go(graphTarget(b.node as GraphNode, env.ctx))}
          >
            <span className="insp-chip">{b.label}</span>
          </Btn>
        ) : (
          <span className="insp-chip insp-gone-dep">{b.label}</span>
        )}
        <Mark state={b.state[0]} word={b.state[1]} pill />
        {b.conflict ? (
          <span className="insp-hold" data-hold="holds" title={HOLD_TITLE.holds}>
            Holds this issue
          </span>
        ) : null}
        {live ? (
          <span className="insp-blk-stage">
            <Journey at={live.stage} tone={live.tone} />
            <span className="insp-blk-stage-w">{live.stageLabel}</span>
            {live.age ? <span className="insp-blk-age num">{live.age}</span> : null}
          </span>
        ) : null}
      </div>
      {b.title ? <p className="insp-blk-title">{b.title}</p> : null}
      {live && (live.prs.length || live.note) ? (
        <div className="insp-blk-detail">
          {live.prs.length ? (
            <span className="insp-blk-prs">
              {live.prs.map((p) => (
                <Mark key={p.num} state={p.mark} word={`${p.num} ${p.word}`} />
              ))}
            </span>
          ) : null}
          {live.note ? <p className="insp-blk-note">{live.note}</p> : null}
        </div>
      ) : null}
      {b.files.length ? (
        <div className="insp-blk-files">
          <Tog
            open={showFiles}
            set={setShowFiles}
            controls={filesId}
            label={`${showFiles ? "Hide" : "Show"} ${plural(b.files.length, "file")} shared with ${b.label}`}
          >
            {plural(b.files.length, "file")}
          </Tog>
          <span id={filesId} className="insp-detail" hidden={!showFiles}>
            {showFiles ? b.files.join(", ") : null}
          </span>
        </div>
      ) : null}
      {editing || b.conflict ? (
        <div className="insp-blk-acts">
          {editing && b.kind === "blocker" ? <EdgeActs n={n} rowKey="blockedBy" otherId={b.id} src={srcOf("blockedBy")} label={b.label} say={env.say} /> : null}
          {b.conflict ? <EdgeActs n={n} rowKey="fileConflict" otherId={b.id} src={srcOf("fileConflict")} label={b.label} say={env.say} /> : null}
        </div>
      ) : null}
    </li>
  );
}

export function IssueDetailBody({
  n,
  env,
}: {
  n: GraphNode;
  env: PanelEnv;
}) {
  const { ctx } = env;
  const [editing, setEditing] = useState(false);
  const openPrs = blockedOpenPrs(n, ctx);
  const blockers = blockerProgressOf(n, ctx);
  const depSrc = new Map(
    depsOf(n, ctx)
      .rows.flatMap((r) => r.list)
      .map((e) => [`${e.act}|${e.id.toLowerCase()}`, e.src]),
  );
  const nextStep = issueNextStep(n, blockers, ctx);
  const issueSteps: { label: string; status: "past" | "now" | "next"; proven?: boolean }[] =
    n.state === "closed"
      ? [
          { label: "Queue", status: "past" },
          { label: "Work", status: "past" },
          { label: "Closed", status: "now", proven: true },
        ]
      : n.ticket && isPendingNode(n)
        ? [
            { label: "Queue", status: "past" },
            { label: "Launch", status: "now" },
            { label: "Build", status: "next" },
          ]
        : n.flowList === "queue" || n.ready
          ? [
              { label: "Unblocked", status: "past" },
              { label: "Ready queue", status: "now" },
              { label: "Launch", status: "next" },
            ]
          : [
              { label: nextStep.nowTitle, status: "now" },
              { label: "Ready queue", status: "next" },
              { label: "Launch", status: "next" },
            ];

  return (
    <>
      <section className="insp-deck-sec" aria-label={isPendingNode(n) && !flowMode(ctx) ? "Ticket" : "Flow"}>
        <div className="insp-ribbon-wrap">
          <ol className="insp-ribbon insp-ribbon-static" aria-label="Flow standing">
            {issueSteps.map((s, idx) => (
              <li
                key={s.label}
                className={`insp-rib-step${s.status === "now" ? ` s-${nextStep.nowTone}` : ""}`}
                data-status={s.status}
                data-tone={s.status === "now" ? nextStep.nowTone : undefined}
                aria-current={s.status === "now" ? "step" : undefined}
              >
                {idx > 0 ? <span className="insp-rib-sep" data-status={s.status} aria-hidden="true" /> : null}
                <span className="insp-rib-pill">
                  {s.status === "past" ? (
                    <svg className="insp-rib-ic insp-rib-passed" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" focusable="false">
                      <circle cx="6" cy="6" r="3.2" fill="currentColor" />
                    </svg>
                  ) : s.status === "next" ? (
                    <svg className="insp-rib-ic" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" focusable="false">
                      <circle cx="6" cy="6" r="4" fill="none" stroke="currentColor" strokeWidth="1.5" strokeDasharray="2 2" />
                    </svg>
                  ) : (
                    <Glyph state={nextStep.nowTone} />
                  )}
                  <span className="insp-rib-lbl">{s.label}</span>
                </span>
              </li>
            ))}
          </ol>
        </div>

        <div className="insp-now-deck" data-tone={nextStep.nowTone}>
          <div className="insp-now-body">
            <p className="insp-issue-lead">{nextStep.nowDetail}</p>
            {blockers.length ? (
              <ul className="insp-blk-list" aria-label="Blocking issues">
                {blockers.map((b) => (
                  <BlockerCard
                    key={b.id}
                    b={b}
                    n={n}
                    srcOf={(act) => depSrc.get(`${act}|${b.id.toLowerCase()}`) ?? "github"}
                    env={env}
                    editing={editing}
                  />
                ))}
              </ul>
            ) : null}
            {openPrs.length ? (
              <ul className="insp-list" aria-label="Holding open pull requests">
                {openPrs.map((p) => {
                  const prLabel = prLinkLabel(p, n.repo);
                  const meta = openPrMeta(p);
                  const href = safeUrl(p.url);
                  return (
                    <li key={`${p.repo}#${p.number}`}>
                      {href ? (
                        <ExtLink className="insp-link" href={href} label={`Open ${prLabel} (${meta}) ${onForge(href)}`}>
                          {prLabel}
                        </ExtLink>
                      ) : (
                        <span>{prLabel}</span>
                      )}{" "}
                      <span className="insp-meta">{`(${meta})`}</span>
                      {p.title ? <span className="insp-detail">{` ${p.title}`}</span> : null}
                    </li>
                  );
                })}
              </ul>
            ) : null}
          </div>
          <div className="insp-then-deck">
            <div className="insp-then-head">
              <span className="insp-next-k">What happens next</span>
              <span className="insp-then-trail">{nextStep.nextTitle}</span>
            </div>
            <p className="insp-then-foot">{nextStep.nextDetail}</p>
          </div>
        </div>
      </section>

      <LinksAndSettings
        n={n}
        env={env}
        showOptIn
        hideTrace
        shownAbove={new Set(blockers.map((b) => refKey(b.id)))}
        editing={editing}
        onEditingChange={setEditing}
      />
    </>
  );
}

const STALE_WORD: Readonly<Record<StaleReason, string>> = {
  failed: "Last GitHub check failed",
  notFound: "GitHub no longer finds this issue",
  identity: "GitHub now shows a different issue here",
};

function escapeRe(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function Highlighted({ text, terms, cls }: { text: string; terms: readonly string[]; cls: string }) {
  const clean = terms.map((t) => t.trim()).filter((t) => t.length >= 2);
  if (!clean.length) return <>{text}</>;
  const re = new RegExp(`(?<![A-Za-z0-9])(${clean.map(escapeRe).join("|")})(?![A-Za-z0-9])`, "gi");
  const parts = text.split(re);
  if (parts.length <= 1) return <>{text}</>;
  return (
    <>
      {parts.map((part, idx) =>
        idx % 2 === 1 ? (
          <mark key={idx} className={cls}>
            {part}
          </mark>
        ) : (
          <Fragment key={idx}>{part}</Fragment>
        ),
      )}
    </>
  );
}

interface PreparedRelaunch {
  id: string;
  target: string;
  nodeId: string | null;
  stoppedWhy: string | null;
}

export function NewReportBody({ i, env, issueLink }: { i: NewIssueView; env: PanelEnv; issueLink: ReactNode }) {
  const gone = useContext(GoneContext);
  const L = labelsOn(i, { tickets: env.ctx.d.tickets, cards: env.ctx.d.attention.due, loose: env.ctx.board.loosePrs });
  const covers = coversOf(i);
  const th = safeUrl(i.threadLink);
  const who = i.threadTitle || "an unknown thread";
  const disposition = i.dismissed ? "dismissed" : i.disposition;
  const launching = env.issueBusy.includes(actKey(i.id, "launch"));
  const insights = reportInsights(i, env.ctx);
  const { severity, senseBy, ageShape, cluster, siblings, overlaps, pulse, room } = insights;
  const repoShort = i.repo ? i.repo.split("/").pop() ?? i.repo : "repo";

  const [prep, setPrep] = useState<PreparedRelaunch | null>(null);
  const relaunchBtn = useRef<HTMLButtonElement>(null);
  const confirmBtn = useRef<HTMLButtonElement>(null);
  const nodeId = i.github?.nodeId ?? null;
  const activePrep = prep && prep.id === i.id ? prep : null;
  const liveValid =
    !gone &&
    activePrep !== null &&
    L.canRelaunch &&
    L.relaunchTarget === activePrep.target &&
    nodeId === activePrep.nodeId;
  const liveStopWhy =
    activePrep === null || liveValid
      ? null
      : gone
        ? `${activePrep.target} is no longer in Triage.`
        : disposition === "closed"
          ? `${activePrep.target} was confirmed closed on GitHub.`
          : disposition === "dismissed"
            ? `${activePrep.target} was dismissed.`
            : disposition === "routed"
              ? `${activePrep.target} is already covered by active work.`
              : nodeId !== activePrep.nodeId
                ? `${activePrep.target} no longer matches the verified GitHub issue identity.`
                : L.relaunchTarget !== activePrep.target
                  ? `The verified target changed from ${activePrep.target} to ${L.relaunchTarget ?? "unknown"}.`
                  : (L.relaunchBlocked ?? "GitHub no longer confirms a current open state.");
  const prepStopWhy = activePrep?.stoppedWhy ?? liveStopWhy;
  const prepValid = activePrep !== null && !prepStopWhy;
  const prepStopped = activePrep !== null && prepStopWhy !== null;
  useEffect(() => {
    if (activePrep && !activePrep.stoppedWhy && liveStopWhy) {
      setPrep((prev) => (prev && prev.id === activePrep.id ? { ...prev, stoppedWhy: liveStopWhy } : prev));
    }
  }, [activePrep, liveStopWhy]);

  const g = i.github;
  const ghTone = g?.stale ? "warn" : g?.state === "open" ? "ok" : "muted";
  const checked =
    g?.checkedAt || i.checkedAtLocal ? (
      <>
        checked <Age iso={g?.checkedAt} local={i.checkedAtLocal} now={env.ctx.now} />
      </>
    ) : null;
  const ghParts: ReactNode[] = g?.stale
    ? [
        `${STALE_WORD[g.stale.reason]} (${g.stale.reason})`,
        g.state === "unknown" ? null : `last known ${g.state}`,
        <>
          stale since <Age iso={g.stale.since} now={env.ctx.now} />
        </>,
        checked,
      ]
    : g?.state === "open"
      ? [checked ? "Verified open" : "Verified open on GitHub", checked]
      : g?.state === "closed"
        ? [
            "Closed on GitHub",
            g.closedAt ? (
              <>
                closed <Age iso={g.closedAt} now={env.ctx.now} />
              </>
            ) : null,
            checked,
          ]
        : ["Not yet checked on GitHub"];

  const sharedTerms = [...new Set(overlaps.flatMap((r) => (r.sharedWords.length ? r.sharedWords : r.shared).map((w) => w.toLowerCase())))].slice(0, 3);
  const sharedQuote = sharedTerms.map((w) => `"${w}"`).join(", ");

  return (
    <>
      <section className="insp-report-top" aria-label={WHY_TITLE[disposition]}>
        <div className="insp-report-verdict" data-tier={severity.tier}>
          <div className="insp-rv-top">
            <ReportGlyph info={severity} decorative />
            <span className="insp-rv-reason" title={reasonTooltip(severity, senseBy)}>
              {severity.plainReason}
            </span>
            {ageShape.band === "aging" || ageShape.band === "stale" ? (
              <span className="insp-rv-age" data-band={ageShape.band}>
                {ageShape.word}
              </span>
            ) : null}
          </div>
          {i.why || L.relaunchBlocked || (L.canRelaunch && L.relaunchTarget) ? (
            <div className="insp-rv-meta">
              {i.why ? <span className="insp-rv-why">{i.why}</span> : null}
              {L.canRelaunch && L.relaunchTarget ? (
                <span className="insp-rv-why">
                  Verified open as <span className="insp-chip">{L.relaunchTarget}</span>. Relaunch starts a new ticket after confirmation.
                </span>
              ) : L.relaunchBlocked ? (
                <span className="insp-rv-why">{L.relaunchBlocked}</span>
              ) : null}
            </div>
          ) : null}
        </div>
        <p className="insp-rv-check" data-tone={ghTone}>
          {ghTone === "ok" ? <Glyph state="done" /> : ghTone === "warn" ? <Glyph state="alert" /> : null}
          <span>
            {ghParts.filter(Boolean).map((part, k) => (
              <Fragment key={k}>
                {k ? " · " : ""}
                {part}
              </Fragment>
            ))}
          </span>
        </p>
      </section>

      {room && !i.dismissed && (L.canLaunch || L.canRelaunch) ? (
        <div className="insp-report-room">
          <SlotCells room={room} />
          <p className="insp-room-note">
            {room.free > 0
              ? "This launch would use the highlighted free slot."
              : "Close or finish a ticket to make room."}
          </p>
        </div>
      ) : null}

      <div className="insp-acts" role="group" aria-label="Actions">
        {L.route ? <RouteAct i={i} route={L.route} className="insp-btn insp-btn-go" /> : null}
        {L.canLaunch ? (
          <Btn
            className="insp-btn insp-btn-go"
            label={L.launchSaid}
            busy={launching}
            onClick={() => env.issue(i, "launch", L.launchSaid)}
          >
            {launching ? "Launching..." : L.launch}
          </Btn>
        ) : null}
        {L.canRelaunch && L.relaunchTarget ? (
          <button
            ref={relaunchBtn}
            type="button"
            className="insp-btn insp-btn-go"
            aria-disabled={gone || undefined}
            aria-expanded={prepValid}
            aria-label={`Relaunch ${L.relaunchTarget}`}
            title={`Confirm relaunch for explicit target ${L.relaunchTarget}`}
            onClick={() => {
              if (gone || !L.canRelaunch || !L.relaunchTarget) return;
              if (prepValid) {
                setPrep(null);
              } else {
                setPrep({ id: i.id, target: L.relaunchTarget, nodeId, stoppedWhy: null });
                requestAnimationFrame(() => confirmBtn.current?.focus());
              }
            }}
          >
            Relaunch…
          </button>
        ) : null}
        <Btn label={L.flipSaid} busy={env.issueBusy.includes(actKey(i.id, L.flipStep))} onClick={() => env.issue(i, L.flipStep, L.flipSaid)}>
          {L.flip}
        </Btn>
        {issueLink}
        {th ? (
          <T3Link className="insp-btn" href={th} label={`Open the thread that filed ${i.label}`}>
            Filing thread
            <Icon name="open" small />
          </T3Link>
        ) : null}
      </div>

      {prepValid ? (
        <div className="insp-relaunch" role="region" aria-label={`Confirm relaunch of ${activePrep.target}`}>
          <p className="insp-meta">
            Relaunch verified open issue <span className="insp-chip">{activePrep.target}</span> as a new ticket?
            {activePrep.nodeId ? " GitHub issue identity is rechecked before dispatch." : ""}
          </p>
          <div className="insp-acts">
            <button
              ref={confirmBtn}
              type="button"
              className="insp-btn insp-primary"
              aria-disabled={launching || undefined}
              aria-busy={launching || undefined}
              onClick={() => {
                if (gone || launching || !prepValid || !L.canRelaunch || L.relaunchTarget !== activePrep.target) return;
                env.issue(i, "launch", `Relaunch ${activePrep.target}`, {
                  target: activePrep.target,
                  nodeId: activePrep.nodeId,
                  relaunch: true,
                });
              }}
            >
              {launching ? "Relaunching..." : `Confirm relaunch ${activePrep.target}`}
            </button>
            <button
              type="button"
              className="insp-btn"
              disabled={launching}
              onClick={(e) => {
                (relaunchBtn.current ?? e.currentTarget.closest<HTMLElement>(".insp")?.querySelector<HTMLElement>("h2"))?.focus();
                setPrep(null);
              }}
            >
              Cancel
            </button>
          </div>
        </div>
      ) : prepStopped ? (
        <div className="insp-relaunch insp-relaunch-stopped" role="status">
          <p className="insp-meta">Relaunch stopped: {prepStopWhy}</p>
          <div className="insp-acts">
            <button
              type="button"
              className="insp-btn"
              onClick={(e) => {
                (relaunchBtn.current ?? e.currentTarget.closest<HTMLElement>(".insp")?.querySelector<HTMLElement>("h2"))?.focus();
                setPrep(null);
              }}
            >
              Close
            </button>
          </div>
        </div>
      ) : null}

      <Sec uid={env.uid} name="note" title={i.note ? "Note from the filing thread" : "Filed"}>
        {i.note ? <Markdown blocks={mdBlocks(i.note, cutShort(i.note.trimEnd()))} className="md insp-text" /> : null}
        <Meta
          parts={[
            i.dismissed ? "Dismissed" : `Filed by ${who}`,
            <Age key="a" iso={i.dismissed ? i.dismissedAt : i.at} local={i.dismissed ? i.dismissedAtLocal : i.atLocal} now={env.ctx.now} />,
          ]}
        />
      </Sec>

      {covers.length ? (
        <Sec uid={env.uid} name="cover" title={disposition === "routed" ? "Covered by" : "Previous coverage"} n={covers.length}>
          <ul className="insp-list insp-cover">
            {covers.map((c) => (
              <li key={`${c.kind}:${c.thread}:${coverPr(c)?.number ?? ""}`} className="insp-w">
                <CoverBadge c={c} label={i.label} />
                <span className="insp-meta">{coverOf(c)?.said}</span>
              </li>
            ))}
          </ul>
        </Sec>
      ) : null}

      {overlaps.length ? (
        <Sec uid={env.uid} name="overlap" title={`Possible overlap in ${repoShort}`} n={overlaps.length}>
          <p className="insp-meta">{`Guess · shares ${sharedQuote} with active work`}</p>
          <ul className="insp-rel-list">
            {overlaps.map((r) => {
              const t: Ticket = r.ticket;
              const title = titleOf(t) || t.label;
              const noteAge = r.latestIso ? age(r.latestIso, env.ctx.now) : "";
              const stWord = overlapWord(r.state);
              const content = (
                <>
                  <div className="insp-rel-top">
                    <Mark state={r.state} word={stWord} />
                    <span className="insp-chip">{t.label}</span>
                    {r.openPrs.length ? (
                      <span className="insp-rel-prs">
                        {r.openPrs.slice(0, 2).map((pr) => (
                          <span key={pr} className="insp-tag num">
                            {pr}
                          </span>
                        ))}
                      </span>
                    ) : null}
                  </div>
                  <span className="insp-rel-t">
                    <Highlighted text={title} terms={r.sharedWords} cls="insp-match" />
                  </span>
                  {r.latestHead ? (
                    <p className="insp-rel-note">
                      <Highlighted text={r.latestHead} terms={r.noteWords} cls="insp-match" />
                      {noteAge ? <span className="insp-rel-age num">{` · ${noteAge}`}</span> : null}
                    </p>
                  ) : null}
                </>
              );
              return (
                <li key={t.thread ?? t.label}>
                  {t.thread ? (
                    <Btn
                      className="insp-rel-btn"
                      label={`Inspect related ${stWord} ticket ${t.label}: ${title}`}
                      onClick={() => env.go({ kind: "ticket", key: t.thread!, worker: null })}
                    >
                      {content}
                    </Btn>
                  ) : (
                    <div className="insp-rel-btn">{content}</div>
                  )}
                </li>
              );
            })}
          </ul>
        </Sec>
      ) : !covers.length && !i.dismissed && disposition !== "closed" ? (
        <p className="insp-clear-overlap">
          <span className="insp-clear-dot" aria-hidden="true" />
          <span>
            No matching active tickets in <b>{repoShort}</b>
            {pulse.open > 0 ? ` (${pulse.running ? `${pulse.running} running, ` : ""}${pulse.open} open on other topics)` : " (no open tickets)"}
          </span>
        </p>
      ) : null}

      {siblings.length ? (
        <Sec uid={env.uid} name="similar" title={siblings.length === 1 ? "Possible duplicate" : "Similar reports"} n={siblings.length}>
          <ul className="insp-rel-list">
            {siblings.map((sib) => {
              const sibAge = sib.at ? age(sib.at, env.ctx.now) : "";
              return (
                <li key={sib.id}>
                  <Btn className="insp-rel-btn" label={`Inspect similar report ${sib.label}`} onClick={() => env.go({ kind: "new", key: sib.id })}>
                    <div className="insp-rel-top">
                      <SimilarGlyph />
                      <span className="insp-chip">{sib.label}</span>
                      <span className="insp-rel-t">
                        {sib.title ? <TaskTitle text={sib.title} shared={cluster?.sharedPrefix ? `${cluster.sharedPrefix} ` : undefined} /> : sib.label}
                      </span>
                      {sibAge ? <span className="insp-rel-age num">{sibAge}</span> : null}
                    </div>
                  </Btn>
                </li>
              );
            })}
          </ul>
        </Sec>
      ) : null}
    </>
  );
}
