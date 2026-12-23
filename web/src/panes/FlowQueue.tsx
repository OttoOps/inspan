import { createContext, Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type MouseEvent, type ReactNode } from "react";
import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowCapacity } from "../api/generated/FlowCapacity";
import type { FlowTicket } from "../api/generated/FlowTicket";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { OpenPrBlock } from "../api/generated/OpenPrBlock";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { WaitReason } from "../api/generated/WaitReason";
import type { WaitSetting } from "../api/generated/WaitSetting";
import { useBoardFilter, useFilterController } from "../filter/FilterProvider";
import { Cue } from "../layout/Cue";
import { Icon } from "../layout/icons";
import { FLOW_FORGE, onForge } from "../forge";
import type { PaneSummary } from "../layout/registry";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { revealField } from "../settings/SectionLinks";
import { useOptionalSettings } from "../settings/SettingsProvider";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { hmAt } from "../shell/time";
import type { FlowRead } from "../store/store";
import { useBoard, useBoardStore, useFlowRead } from "../store/react";
import { RUN_ASK, useAskJump, useRunJump } from "./AskLink";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { Mark, type MarkState } from "./Mark";
import { focusFirst, rowIn, useFocusBack, type Back } from "./focusBack";
import { usePaneMemory } from "./memory";
import { MAP_FOCUS, occupants, type Occupant } from "./queueMap";
import { useNodeTarget } from "./nodeTarget";
import { ThreadLink } from "./NeedsYou";
import { CalmPlate, useClearFilterAction } from "./Calm";
import { refKey, safeUrl } from "./needs";
import { FOLDED_LINE, nothingQueued, useQueueFold } from "./queueFold";
import { land } from "./land";
import { useRevealRouting, useRoutingShown } from "./routingReveal";
import { PRESS_ONLY, useSteady } from "./steady";
import { AGE_TICK_MS, useNow } from "./hooks";
import { useDispatch } from "./useDispatch";
import { nextUp } from "./queueLead";
import {
  ACTOR_SAYS,
  blockedFacts,
  closureOnly,
  moreConditions,
  capacityOf,
  flowPhase,
  heldSays,
  hotBlocked,
  isExternal,
  issueId,
  LAUNCH_SAYS,
  nodeOf,
  openPrMeta,
  prLinkLabel,
  priorityWord,
  readyFacts,
  readyWhy,
  refText,
  runOpen,
  SETTING_NAME,
  slotReason,
  slotsLine,
  slotsShort,
  WAIT_WORD,
  waitLinks,
  waitSentence,
  waitTone,
  type RefLike,
  type Seg,
  type WaitLink,
} from "./queue";
import "./newIssues.css";
import "./queue.css";

export const FLOW_OPEN_KEY = "flow:open";
export const FLOW_OPEN: Readonly<Record<"blocked" | "skipped", boolean>> = { blocked: true, skipped: true };

export const FLOW_OFF = `To enable the ${FLOW_FORGE.name} queue, set the ${SETTING_NAME["flow.maxTickets"]} in Settings → Flow queue.`;

function RefLink({ r, home, near }: { r: RefLike; home: string | null; near?: readonly RefLike[] }) {
  const text = refText(r, home, near);
  const u = safeUrl(r.url);
  const slot = useContext(WaitActs)?.slots.get(refKey(issueId(r)));
  const link = u ? (
    <a href={u} target="_blank" rel="noopener noreferrer" title={r.title ?? undefined}>
      {text}
    </a>
  ) : (
    <span>{text}</span>
  );
  return slot ? <span className="fq-ref">{link} <SlotBadge slot={slot} /></span> : link;
}

function SlotBadge({ slot }: { slot: Occupant }) {
  const run = slot.state === "run";
  return (
    <span className={`fq-live s-${slot.markState}`}>
      <Mark state={slot.markState} word={[slot.shortState, run ? slot.age : ""].filter(Boolean).join(" ")} mins={run ? slot.mins : null} />
    </span>
  );
}

function PrLink({ pr, home }: { pr: OpenPrBlock; home: string | null }) {
  const text = prLinkLabel(pr, home);
  const u = safeUrl(pr.url);
  return u ? (
    <a href={u} target="_blank" rel="noopener noreferrer" title={pr.title ?? undefined}>
      {text}
    </a>
  ) : (
    <span>{text}</span>
  );
}

export function Segs({ segs }: { segs: readonly Seg[] }) {
  return (
    <>
      {segs.map((s, i) =>
        typeof s === "string" ? <Fragment key={i}>{s}</Fragment> : "pr" in s ? <PrLink key={i} pr={s.pr} home={s.home} /> : <RefLink key={i} r={s.ref} home={s.home} near={s.near} />,
      )}
    </>
  );
}

interface RowIssue extends RefLike {
  title: string;
  priority: string | null;
  blockers?: BlockedIssue["blockers"];
  external?: boolean;
}

interface WaitAct {
  v: FlowView;
  cards: readonly PlacedCard[];
  slots: ReadonlyMap<string, Occupant>;
  card: (card: PlacedCard, from: HTMLElement) => void;
  run: (id: string, from: HTMLElement) => void;
  setting: ((key: WaitSetting, from: HTMLElement) => void) | null;
  issue: (node: GraphNode, from: HTMLElement) => void;
  refused: Refusal | null;
}

interface Refusal {
  text: string;
  key: string | null;
}

const WaitActs = createContext<WaitAct | null>(null);

const SETTING_WAIT_MS = 15_000;

export function focusSetting(key: WaitSetting) {
  const seen = new MutationObserver(() => seek());
  const stop = () => {
    seen.disconnect();
    clearTimeout(timer);
    document.removeEventListener("pointerdown", stop, true);
    document.removeEventListener("keydown", stop, true);
  };
  const timer = setTimeout(stop, SETTING_WAIT_MS);
  let opened = false;
  function seek() {
    const dlg = document.getElementById("settings-dlg") as HTMLDialogElement | null;
    if (dlg?.open) opened = true;
    else if (opened) return stop();
    const field = dlg?.querySelector<HTMLElement>(`[data-uid$="|${key}"]`);
    if (!dlg?.open || !field?.isConnected || field.closest("[hidden]")) return;
    const el = revealField(field);
    stop();
    el.scrollIntoView?.({ block: "center" });
    el.focus({ preventScroll: true });
  }
  seen.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden", "open"] });
  document.addEventListener("pointerdown", stop, true);
  document.addEventListener("keydown", stop, true);
  requestAnimationFrame(seek);
}

function WaitGo({ l, row, near, group, source }: { l: WaitLink; row: RowIssue; near: readonly RefLike[]; group?: boolean; source?: boolean }) {
  const act = useContext(WaitActs);
  if (!act) return null;
  const stop = (e: MouseEvent) => e.stopPropagation();
  if (l.kind === "card") {
    const c = act.cards.find((x) => x.id === l.id);
    if (!c) return <span className="fq-gone">{`launch card ${l.id}, no longer open`}</span>;
    return (
      <button type="button" className="ni-btn fq-go" data-go="card" data-ask={l.id} aria-label={`Answer launch card ${l.id} for ${row.label} in Needs you`} onClick={(e) => (stop(e), act.card(c, e.currentTarget))}>
        {`Answer card ${l.id}`}
      </button>
    );
  }
  if (l.kind === "run") {
    return (
      <button type="button" className="ni-btn fq-go" data-quiet="" data-go="run" data-ask={`${RUN_ASK}${l.id}`} aria-label={`Open run ${l.id} in Flow runs`} onClick={(e) => (stop(e), act.run(l.id, e.currentTarget))}>
        {`Run ${l.id}`}
      </button>
    );
  }
  if (l.kind === "pr") {
    const label = prLinkLabel(l.pr, row.repo);
    const meta = openPrMeta(l.pr);
    const u = safeUrl(l.pr.url);
    return u ? (
      <a
        className="ni-btn fq-go"
        data-quiet=""
        data-go="pr"
        href={u}
        target="_blank"
        rel="noopener noreferrer"
        title={l.pr.title ?? undefined}
        aria-label={`Open ${label} (${meta}) ${onForge(u)}`}
        onClick={stop}
      >
        {`Open ${label} (${meta})`}
      </a>
    ) : (
      <span className="fq-gone">{`${label} (${meta})`}</span>
    );
  }
  if (l.kind === "setting") {
    const name = SETTING_NAME[l.key];
    if (!act.setting) return <span className="fq-gone">{`${name} (${l.key}) in Settings`}</span>;
    const open = act.setting;
    return (
      <button type="button" className="ni-btn fq-go" data-quiet="" data-go="setting" data-setting={l.key} aria-label={`Open the ${name} setting, ${l.key}`} onClick={(e) => (stop(e), open(l.key, e.currentTarget))}>
        {`${name} setting`}
      </button>
    );
  }
  const ref = refText(l.ref, row.repo, near);
  const text = group ? issueId(l.ref) : source && ref.startsWith("#") ? l.ref.label : ref;
  const node = l.self ? null : nodeOf(act.v, l.ref);
  const u = safeUrl(l.ref.url);
  const title = source ? row.blockers?.find(r => issueId(r) === issueId(l.ref))?.title : null;
  if (node) {
    const inspect = (
      <button type="button" className="ni-btn fq-go" data-quiet="" data-go="issue" data-issue={issueId(l.ref)} aria-label={`Inspect ${l.ref.repo}#${l.ref.number}`} onClick={(e) => (stop(e), act.issue(node, e.currentTarget))}>
        {`Inspect ${text}`}
      </button>
    );
    if ((!source && !group) || !u) return inspect;
    return (
      <span className="fq-pair">
        {inspect}
        <a href={u} target="_blank" rel="noopener noreferrer" className="fq-open" title={title ?? undefined} aria-label={`Open ${issueId(l.ref)} ${onForge(u)}`} onClick={stop}>
          <Icon name="open" />
        </a>
      </span>
    );
  }
  return u ? (
    <a className="ni-btn fq-go" data-quiet="" data-go="issue" title={title ?? undefined} href={u} target="_blank" rel="noopener noreferrer" aria-label={`Open ${l.ref.repo}#${l.ref.number} ${onForge(u)}`}>
      {`Open ${text}`}
    </a>
  ) : (
    <span className="fq-gone">{text}</span>
  );
}

function WaitLine({ w, row, said, sharedAction, closures, hasReasonFact = false }: { w: WaitReason | null | undefined; row: RowIssue; said: boolean; sharedAction: boolean; closures: boolean; hasReasonFact?: boolean }) {
  const act = useContext(WaitActs);
  const refused = act?.refused;
  if (!w) {
    if (said || hasReasonFact) return null;
    return (
      <span className="fq-3" data-part="wait">
        <span className="fq-next">Wait reason unknown.</span>
      </span>
    );
  }
  const { links: targets, advisory } = waitLinks(w, row);
  const links = sharedAction ? [] : targets;
  const near = [...links.flatMap((l) => (l.kind === "issue" ? [l.ref] : [])), ...advisory];
  return (
    <span className="fq-3" data-part="wait" data-tone={waitTone(w)} data-actor={w.actor} data-hold={w.hold}>
      <span className={`fq-who${said || w.actor !== "person" ? " sr" : ""}`} data-part="who">
        {ACTOR_SAYS[w.actor]}
      </span>
      <span className={said || w.actor !== "person" ? "sr" : undefined} aria-hidden="true"> · </span>
      <span className={`fq-next${said || closures ? " sr" : ""}`} data-part="next">
        {waitSentence(w)}
      </span>
      {closures ? <span className="fq-closure" aria-hidden="true">{links.length === 1 ? "Must close first" : "All must close first"}</span> : null}
      {links.length ? (
        <span className="fq-gos" role="group" aria-label={`Act on ${row.label}`}>
          {links.map((l) => {
            const key = l.kind === "issue" ? `issue:${issueId(l.ref)}` : l.kind === "pr" ? `pr:${l.pr.repo}#${l.pr.number}` : l.kind === "setting" ? `setting:${l.key}` : `${l.kind}:${l.id}`;
            const slot = closures && l.kind === "issue" ? act?.slots.get(refKey(issueId(l.ref))) : undefined;
            const go = <WaitGo key={key} l={l} row={row} near={near} source={closures} />;
            return slot ? <span key={key} className="fq-ref">{go} <SlotBadge slot={slot} /></span> : go;
          })}
        </span>
      ) : null}
      {refused && refused.key === issueId(row) ? (
        <span className="fq-refused" data-part="refused">
          {refused.text}
        </span>
      ) : null}
      {advisory.length ? (
        <details className="fq-adv">
          <summary aria-label={`${advisory.length} related to ${row.label}`}>{`${advisory.length} related`}</summary>
          <span data-part="advisory">
            {"Advisory, holds nothing: "}
            {advisory.map((r, k) => (
              <Fragment key={issueId(r)}>
                {k ? ", " : null}
                <RefLink r={r} home={row.repo} near={near} />
              </Fragment>
            ))}
          </span>
        </details>
      ) : null}
    </span>
  );
}

interface RowProps {
  i: RowIssue;
  n: number;
  facts: readonly Seg[][];
  node: GraphNode | null;
  external: boolean;
  wait: WaitReason | null | undefined;
  hot?: boolean;
  said?: boolean;
  sharedAction?: boolean;
  closures?: boolean;
  hasReasonFact?: boolean;
  first?: "live" | "stale";
  target: InspectTarget | null;
}

const NO_PRIORITY = "No priority";

export const waitKey = (w: WaitReason | null | undefined): string => {
  if (!w) return "";
  const ids = w.kind === "blocker" ? w.targets.filter(x => x.kind === "issue").map(issueId) : [];
  return JSON.stringify([w.actor, w.kind, w.hold, waitSentence(w), ids]);
};

const SHARE_MIN = 3;

export function sharedWait(waits: readonly (WaitReason | null | undefined)[]): { key: string; line: string } | null {
  const n = new Map<string, number>();
  for (const w of waits) if (w) n.set(waitKey(w), (n.get(waitKey(w)) ?? 0) + 1);
  const [key, count] = [...n].sort((a, b) => b[1] - a[1])[0] ?? ["", 0];
  if (count < SHARE_MIN) return null;
  const shared = waits.find(w => w && waitKey(w) === key);
  if (!shared) return null;
  const said = waitSentence(shared);
  const all = count === waits.length ? `All ${count}` : `${count}`;
  return { key, line: `${all} ${said.replace(/^Waits /, "wait ").replace(/^Moves /, "move ")}` };
}

export function sharedSetting(waits: readonly (WaitReason | null | undefined)[]): WaitSetting | undefined {
  const target = waits[0]?.targets[0];
  if (waits.length < SHARE_MIN || target?.kind !== "setting") return;
  const key = waitKey(waits[0]);
  return waits.every((w) => w && waitKey(w) === key && w.targets.length === 1 && w.targets[0]?.kind === "setting" && w.targets[0].key === target.key)
    ? target.key
    : undefined;
}

function FlowRow({ i, n, facts, node, external, wait, hot, said = false, sharedAction = false, closures = false, hasReasonFact = false, first, target }: RowProps) {
  const { current, inspect } = useInspector();
  const [focus, setFocus] = usePaneMemory<string | null>(MAP_FOCUS, null);
  const id = issueId(i);
  const gh = safeUrl(i.url);
  const click = (e: MouseEvent<HTMLLIElement>) => {
    const el = e.target as HTMLElement;
    if (!target || e.defaultPrevented || e.button !== 0 || el.closest("a, button, summary")) return;
    if (String(window.getSelection?.() ?? "")) return;
    const btn = e.currentTarget.querySelector<HTMLElement>(".fq-t");
    if (btn) inspect(target, btn);
  };
  const link = wait?.kind === "external" && said && wait.targets.length === 1 ? wait.targets[0] : null;
  const own = !!gh && link?.kind === "issue" && issueId(link) === id && safeUrl(link.url) === gh;
  const shown = facts.filter((f) => f.length);
  const priority = priorityWord(i.priority);
  const tone = wait ? waitTone(wait) : "hold";
  return (
    <li
      className="fq-row peeks"
      data-key={id}
      data-issue={node?.id ?? id}
      data-hot={hot ? "" : undefined}
      data-first={first === "live" ? tone : first}
      data-said={said ? "" : undefined}
      data-closures={closures ? "" : undefined}
      data-shared={sharedAction && wait?.kind === "blocker" ? "" : undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      onClick={click}
    >
      <span className="fq-n num" aria-hidden={n ? undefined : true}>
        {n || ""}
      </span>
      {node ? (
        <button type="button" className="fq-trace" aria-label={`Trace ${id} in the queue`} aria-pressed={focus === node.id} onClick={() => {
          setFocus(node.id);
          requestAnimationFrame(() => {
            const path = document.querySelector<HTMLElement>(".qp");
            path?.focus({ preventScroll: true });
            path?.scrollIntoView?.({ block: "nearest" });
          });
        }}><Icon name="graph" /></button>
      ) : null}
      <span className="fq-1">
        <span className="fq-id">
          <span className="fq-l" title={id}>
            {gh ? (
              <a
                href={gh}
                target="_blank"
                rel="noopener noreferrer"
                data-go={own ? "issue" : undefined}
                aria-label={own ? `Open ${id} ${onForge(gh)}` : `Open issue ${i.label} ${onForge(gh)}`}
              >
                {i.label}{own ? <Icon name="open" small /> : null}
              </a>
            ) : (
              i.label
            )}
          </span>
          <span className={priority ? "fq-priority" : "sr"} data-priority={priority?.toLowerCase()}>{priority ? <>{priority}<span className="sr"> priority</span></> : NO_PRIORITY}</span>
        </span>
        {target ? (
          <button type="button" className="fq-t" title={i.title || undefined} aria-label={`Inspect ${i.label}${i.title ? `: ${i.title}` : ""}`} onClick={(e) => inspect(target, e.currentTarget)}>
            {i.title || "Inspect"}
          </button>
        ) : (
          <span className="fq-t fq-t-plain" title={i.title || undefined}>
            {i.title}
          </span>
        )}
        {first === "live" ? <span className="fq-first" data-tone={tone} aria-hidden={tone === "hold" ? undefined : true}>{wait && tone !== "hold" ? WAIT_WORD[wait.kind] : "Up next"}</span> : null}
        {external ? (
          <span className={`fq-pill${said ? " sr" : ""}`}>
            <Mark state="external" word="external" pill />
          </span>
        ) : null}
        {wait ? (
          <span className={`fq-slot${said || closures || first || wait.kind === "blocker" || (external && wait.kind === "external") ? " sr" : ""}`} data-tone={waitTone(wait)} data-offer={wait.kind === "offered" ? "" : undefined} data-part="slot">
            {WAIT_WORD[wait.kind]}
          </span>
        ) : null}
      </span>
      {shown.length ? (
        <span className="fq-2" data-part="why">
          {shown.map((f, k) => {
            const quiet = k === 0 && wait?.kind === "external" && f.length === 1 && shown.length > 1;
            return (
              <span key={k} className={quiet ? "sr" : "fq-fact"}>
                {k ? <span className="fq-sep" aria-hidden="true"> · </span> : null}
                <Segs segs={f} />
              </span>
            );
          })}
        </span>
      ) : null}
      <WaitLine w={wait} row={i} said={said} sharedAction={sharedAction || own} closures={closures} hasReasonFact={hasReasonFact} />
    </li>
  );
}

export function commonBlocker(rows: readonly BlockedIssue[]) {
  if (rows.length < SHARE_MIN) return;
  const links = rows.map((b) => {
    if (b.wait?.kind !== "blocker" || b.wait.targets.length !== 1 || b.external || b.blockedLabel || moreConditions(b)) return;
    const link = waitLinks(b.wait, b).links[0];
    if (link?.kind !== "issue" || link.self) return;
    if (!b.blockers.every((ref) => issueId(ref) === issueId(link.ref) && ref.url === link.ref.url)) return;
    return link;
  });
  const first = links[0];
  const key = waitKey(rows[0]?.wait);
  if (!first || !links.every((l, i) => l && waitKey(rows[i]?.wait) === key &&
    issueId(first.ref) === issueId(l.ref) && first.ref.url === l.ref.url)) return;
  return first;
}

interface Block {
  b: BlockedIssue;
  node: GraphNode | null;
  external: boolean;
  hot: boolean;
}

function outsideBatch(blocked: readonly Block[], share: ReturnType<typeof sharedWait>): Block[] {
  if (!share) return [];
  const same = blocked.filter(({ b }) => b.wait?.kind === "external" && waitKey(b.wait) === share.key);
  if (same.length < SHARE_MIN || same.length === blocked.length) return [];
  for (const { b, hot } of same) {
    const action = b.wait?.targets[0];
    if (hot || !b.external || b.blockers.length || moreConditions(b)) return [];
    if (!action) continue;
    if (action.kind !== "issue" || b.wait?.targets.length !== 1 || issueId(action) !== issueId(b) || !safeUrl(b.url) || safeUrl(action.url) !== safeUrl(b.url)) return [];
  }
  return same;
}

function ExternalWork({ items, reason, children }: { items: readonly Block[]; reason: string; children: ReactNode }) {
  const high = items.filter(({ b }) => b.priority === "high").length;
  const label = `${items.length} waiting on outside work`;
  const plain = items[0]?.b.wait?.next === "the outside work finishes, then a person removes the blocked: external label";
  return (
    <li className="fq-outside">
      <details>
        <summary>
          {label}
          {high ? <strong>{` · ${high} high priority`}</strong> : null}
          <span className="fq-after">{plain ? <>When it finishes, remove <b>blocked: external</b>.</> : reason}</span>
        </summary>
        <ul className="fq-list" aria-label={label}>{children}</ul>
      </details>
    </li>
  );
}

interface Col {
  id: "ready" | "blocked" | "skipped";
  title: string;
  mark: MarkState;
  rows: ReactNode[];
  share: ReactNode;
  total: number;
  why?: string;
}

function Fold({ col, open, onToggle, filtering, count }: { col: Col; open: boolean; onToggle: () => void; filtering: boolean; count: number | string }) {
  const listId = `fq-${col.id}-list`;
  return (
    <section className="fq-col" data-col={col.id} aria-label={col.title}>
      <button type="button" className="fq-h fq-fold" aria-expanded={open} aria-controls={listId} onClick={onToggle}>
        <svg className="fq-chev" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
          <path d="M4 6l4 4 4-4" />
        </svg>
        <Mark state={col.mark} word={col.title} />
        <span className="fq-hn num">{filtering ? count : col.total}</span>
      </button>
      {open && col.share ? <p className="fq-share">{col.share}</p> : null}
      <ul className="fq-list" id={listId} aria-label={`${col.title} issues`} hidden={!open}>
        {col.rows}
      </ul>
    </section>
  );
}

function useFlowData() {
  const board = useBoard((s) => s.board);
  const snap = useBoard((s) => s.flow);
  return { board, snap, v: board?.flow ? snap.data : null };
}

export function freshLine(r: FlowRead): string {
  const at = r.syncedAt ? hmAt(r.syncedAt) : "";
  if (r.kind === "unconfigured") return "";
  if (!r.view) return r.kind === "failed" ? "Not read yet." : "Reading the flow queue.";
  if (!r.live) return at ? `Last read ${at}.` : "Last read.";
  if (r.refreshing) return at ? `Refreshing. Read at ${at}.` : "Refreshing.";
  return at ? `Read at ${at}.` : "";
}

const PH_ROWS = 3;

function Placeholder({ failed }: { failed: boolean }) {
  return (
    <div className="fq-strip" data-read={failed ? "failed" : "first"}>
      <section className="fq-col" data-col="ready" aria-labelledby="fq-ready-h">
        <h3 className="fq-h" id="fq-ready-h">
          <Mark state={failed ? "fail" : "idle"} word="Ready" />
          <span className="fq-why meta">{failed ? "unknown" : "reading"}</span>
        </h3>
        {failed ? (
          <p className="pane-note fq-empty">Unknown until the flow queue is read. Refresh to try again, or use Launch to start work now.</p>
        ) : (
          <ol className="fq-list" aria-hidden="true">
            {Array.from({ length: PH_ROWS }, (_, k) => (
              <li key={k} className="fq-ph-row">
                <span />
                <span className="fq-1">
                  <span className="fq-ph-l" />
                  <span className="fq-ph-t" />
                </span>
              </li>
            ))}
          </ol>
        )}
      </section>
    </div>
  );
}

const otherCap = (c: FlowCapacity) => c.heldBy === "execution" || c.heldBy === "tickets";

function TicketList({ name, tickets }: { name: string; tickets: readonly FlowTicket[] }) {
  const id = useId();
  if (!tickets.length) return null;
  return (
    <div>
      <p id={id} className="fq-slot-h">{name}</p>
      <ul aria-labelledby={id}>
        {tickets.map((t, i) => {
          const link = safeUrl(t.link);
          const issue = safeUrl(t.url);
          const ref = issueId(t);
          const reason = slotReason(t);
          return (
            <li key={t.thread ?? `${ref}:${i}`}>
              {t.thread && link ? (
                <ThreadLink href={link} label={`Open thread ${ref}`}>{ref}</ThreadLink>
              ) : issue ? (
                <a href={issue} target="_blank" rel="noopener noreferrer" aria-label={`Open issue ${ref} ${onForge(issue)}`}>{ref}</a>
              ) : ref}
              {reason ? <span className="fq-no-slot"> {reason}</span> : null}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function SlotDetails({ v, live }: { v: FlowView; live: boolean }) {
  const cap = capacityOf(v);
  const idle = cap.idleReleaseMinutes;
  const open = (v.runs ?? []).filter(runOpen).length;
  const rest = [
    cap.tickets.cap ? `Tickets ${cap.tickets.used}/${cap.tickets.cap}` : "",
    cap.execution.cap ? `Exec ${cap.execution.used}/${cap.execution.cap}` : "",
  ].filter(Boolean);
  return (
    <details className="fq-limits">
      <summary className="num">
        <span className="sr">Tickets and limits: </span>
        {live ? (
          <>
            <span className={rest.length ? "fq-flow-cap" : undefined}>
              {`Flow ${cap.flow.used}/${cap.flow.cap}${rest.length ? " · " : ""}`}
            </span>
            {rest.join(" · ")}
          </>
        ) : (
          "Limits from the last read"
        )}
      </summary>
      <div className="fq-limit-data">
        <p className="fq-cap-line num">{live ? "" : "Last read · "}{slotsLine(v)}</p>
        <p className="num">{v.queue.length} ready · {v.blocked.length} blocked · {v.skipped.length} skipped · {open} open {open === 1 ? "run" : "runs"}</p>
        <p>{LAUNCH_SAYS[v.launch || "ask"]}</p>
        {live && otherCap(cap) ? null : <p>{heldSays(cap)}</p>}
        <p>Tickets for issues in the flow, and flow launches, use flow slots. Paused tickets{idle > 0 ? `, and tickets idle for ${idle} ${idle === 1 ? "minute" : "minutes"},` : ""} free theirs. Workers also need execution slots.</p>
        <TicketList name="In flow slots" tickets={v.running.filter((t) => !t.uncounted)} />
        <TicketList name="Take no flow slot" tickets={v.running.filter((t) => t.uncounted)} />
      </div>
    </details>
  );
}

export function FlowQueue() {
  const { board, snap, v: fresh } = useFlowData();
  const read = useFlowRead();
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const filter = useBoardFilter();
  const { inspect } = useInspector();
  const targetOf = useNodeTarget();
  const composer = useOptionalComposer();
  const clearFilter = useClearFilterAction();
  const launchRef = composer?.launchRef;
  const [open, setOpen] = usePaneMemory(FLOW_OPEN_KEY, FLOW_OPEN);
  const [closedErr, setClosedErr] = usePaneMemory<string | null>("flow:closedErr", null);
  const [said, setSaid] = useState("");
  const filterCtl = useFilterController();
  const [refused, setRefused] = useState<Refusal | null>(null);
  const from = useRef<string | null>(null);
  useEffect(() => setRefused(null), [filter.sig]);
  const say = useCallback(
    (text: string) => {
      setRefused({ text, key: from.current });
      if (filterCtl) filterCtl.announce(text);
      else setSaid(text);
    },
    [filterCtl],
  );
  const askJump = useAskJump(say);
  const runJump = useRunJump(say);
  const settings = useOptionalSettings();
  const view = useDispatch(useNow(AGE_TICK_MS));
  const pane = useRef<HTMLDivElement>(null);
  const refreshBtn = useRef<HTMLButtonElement>(null);
  const errBack: Back = () => [refreshBtn.current, rowIn(pane.current)];
  const fold = useQueueFold(pane);
  const revealRouting = useRevealRouting();
  const routing = useSteady(useRoutingShown(), PRESS_ONLY);
  const focused = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    const was = focused.current;
    if (!was || was.isConnected) return;
    focused.current = null;
    if (document.activeElement && document.activeElement !== document.body) return;
    const joined = was.matches(".fq-folded-new") ? [rowIn(pane.current), pane.current?.querySelector<HTMLElement>(".fq-fold")] : [];
    focusFirst(...joined, refreshBtn.current);
  });
  const keepFocus = {
    onFocus: (e: FocusEvent<HTMLElement>) => {
      focused.current = e.target.closest(".fq-row") ? null : e.target;
    },
    onBlur: (e: FocusEvent<HTMLElement>) => {
      if (e.target.isConnected) focused.current = null;
    },
  };
  const v = useSteady(fresh);
  const errNow = !board?.flow ? null : snap.error ? `Could not read the flow queue: ${snap.error.message}` : fresh?.stale ? `${FLOW_FORGE.name} read failed. Showing the last queue.` : null;
  const err = useSteady(errNow, PRESS_ONLY);

  const cards = board?.cards;
  const waitsNow = useMemo(() => (read.live && fresh?.enabled ? new Map(fresh.queue.map((i) => [issueId(i), i.wait ?? null] as const)) : null), [read.live, fresh]);
  const waitOf = useSteady(waitsNow, PRESS_ONLY);
  const rows = useMemo(() => {
    if (!v?.enabled) return null;
    const ready = v.queue.map((i, n) => ({ i, n: n + 1, node: nodeOf(v, i), external: isExternal(v, i), wait: waitOf?.get(issueId(i)) ?? null, phase: flowPhase(v, i, ["ready"]) }));
    const blocked = v.blocked.map((b) => ({ b, node: nodeOf(v, b), external: isExternal(v, b), hot: hotBlocked(v, b), phase: flowPhase(v, b, ["blocked"]) }));
    const skipped = v.skipped.map((i) => ({ i, node: nodeOf(v, i), external: isExternal(v, i), phase: flowPhase(v, i, []) }));
    return { ready, blocked, skipped };
  }, [v, waitOf]);
  const live = useSteady(read.live, PRESS_ONLY);
  const freshText = useSteady(freshLine(read), PRESS_ONLY);
  const latest = useSteady(fresh, PRESS_ONLY);
  const slotsNow = useMemo(() => new Map(view?.fx.view && live ? occupants(view, view.fx.view).reverse().map((o) => [refKey(o.id), o] as const) : []), [view, live]);
  const slots = useSteady(slotsNow, PRESS_ONLY);
  const canSet = !!settings && settings.access !== "models";
  const show = settings?.show;
  const openSetting = useCallback((key: WaitSetting, from: HTMLElement) => {
    if (!canSet || !show) return;
    show(null, from, "flow");
    focusSetting(key);
  }, [canSet, show]);
  const acts = useMemo<WaitAct | null>(() => {
    if (!v) return null;
    const mark = (el: HTMLElement) => {
      from.current = el.closest<HTMLElement>("[data-key]")?.dataset.key ?? null;
      setRefused(null);
    };
    return {
      v,
      cards: cards ?? [],
      slots,
      card: (c, el) => (mark(el), askJump(c, el)),
      run: (id, el) => (mark(el), runJump(id, el)),
      setting: canSet ? openSetting : null,
      issue: (node, el) => inspect(targetOf(node), el),
      refused,
    };
  }, [v, cards, slots, askJump, runJump, canSet, openSetting, inspect, targetOf, refused]);

  const build = useCallback(
    (row: HTMLElement): MenuSpec | null => {
      const key = row.dataset.key;
      if (!key || !v) return null;
      const i = [...v.queue, ...v.blocked, ...v.skipped].find((x) => issueId(x) === key);
      if (!i) return null;
      const node = nodeOf(v, i);
      const gh = safeUrl(i.url);
      const opener = row.querySelector<HTMLElement>(".fq-t") ?? row;
      const refs = new Map<string, string>();
      for (const a of row.querySelectorAll<HTMLAnchorElement>('[data-part="why"] a')) {
        const href = a.getAttribute("href");
        if (href && !refs.has(href)) refs.set(href, a.textContent ?? href);
      }
      return {
        label: `Actions for ${i.label}`,
        items: [
          node ? { id: "inspect", label: "Inspect", name: `Inspect ${i.label}`, run: () => inspect(targetOf(node), opener) } : null,
          gh ? { id: "forge", label: `Open ${onForge(gh)}`, href: gh, name: `Open issue ${i.label} ${onForge(gh)}` } : null,
          launchRef && !(node && (node.ticket || node.state === "closed")) ? { id: "launch", label: "Launch…", name: `Launch a ticket for ${i.label}`, run: () => launchRef(key, opener) } : null,
          "sep",
          ...[...refs].map(([href, text]) => ({ id: `ref:${href}`, label: `Open ${text}`, href })),
          "sep",
          {
            id: "copy",
            label: "Copy reference",
            name: `Copy reference ${key}`,
            run: () => {
              const fail = () => setSaid(`Could not copy ${key}. It is ${key}.`);
              try {
                navigator.clipboard.writeText(key).then(() => setSaid(`Copied ${key}.`), fail);
              } catch {
                fail();
              }
            },
          },
        ],
      };
    },
    [v, inspect, launchRef, targetOf],
  );
  const [menuOn, menu] = useRowMenu(".fq-row", build);

  if (!board) return <p className="pane-note">Loading the board.</p>;

  const showErr = err && err !== closedErr ? err : null;
  const busy = snap.loading;

  const refresh = () => {
    setClosedErr(null);
    void store.refreshFlow({ force: true });
  };

  const ctl = (
    <div className="fq-ctl peeks">
      {freshText ? (
        <span className={live ? "fq-fresh meta peek" : "fq-fresh meta"} data-touch="off" data-part="fresh">
          {freshText}
        </span>
      ) : null}
      <button
        ref={refreshBtn}
        type="button"
        className="ni-btn"
        data-quiet=""
        aria-label={`Refresh the flow queue from ${FLOW_FORGE.name}`}
        aria-busy={busy || undefined}
        onClick={refresh}
      >
        <Cue icon="refresh" word="Refresh" />
      </button>
    </div>
  );

  const status = (
    <p className="sr" role="status" aria-live="polite">
      {said}
    </p>
  );

  if (!board.flow) {
    return (
      <div ref={pane} className="fq-pane" data-read={read.kind}>
        {status}
        <CalmPlate
          kind="empty"
          size="compact"
          icon="queue"
          className="fq-enable"
          title={canSet ? `Enable the ${FLOW_FORGE.name} queue` : FLOW_OFF}
          detail={canSet ? "Auto-launch pulls ready issues into free slots." : undefined}
          action={
            canSet
              ? {
                  label: "Set the flow ticket limit",
                  dataSetting: "flow.maxTickets",
                  onClick: (el) => openSetting("flow.maxTickets", el),
                }
              : null
          }
        />
      </div>
    );
  }

  if (!v || !rows) {
    return (
      <div ref={pane} className="fq-pane" data-read={read.kind} aria-busy={!v && !snap.error ? true : undefined} {...keepFocus}>
        {status}
        {ctl}
        {showErr ? <ErrStrip text={showErr} back={errBack} onClose={() => setClosedErr(showErr)} /> : null}
        {v ? <p className="pane-note">The flow queue is not enabled.</p> : <Placeholder failed={!!snap.error} />}
      </div>
    );
  }

  const readyRows = rows.ready.filter((r) => filter.flowIssue(r.i, r.phase));
  const blockedRows = rows.blocked.filter((r) => filter.flowIssue(r.b, r.phase));
  const skippedRows = rows.skipped.filter((r) => filter.flowIssue(r.i, r.phase));
  const toggle = (k: "blocked" | "skipped") => setOpen((o) => ({ ...o, [k]: !o[k] }));
  const cap = capacityOf(v);
  const waits = readyRows.map((r) => r.wait);
  const upNext = nextUp(v);
  const nextNow = latest && nextUp(latest);
  const confirmed = live && !!upNext && !!nextNow && issueId(nextNow) === issueId(upNext);
  const readyShare = sharedWait(waits);
  const unknown = waits.length >= SHARE_MIN && waits.every(w => !w);
  const setting = sharedSetting(waits);
  const reason = sharedWait(blockedRows.filter((r) => r.b.wait?.kind === "external").map((r) => r.b.wait));
  const outside = read.live && !filter.on ? outsideBatch(blockedRows, reason) : [];
  const grouped = new Set(outside);
  const primary = blockedRows.filter((r) => !grouped.has(r));
  const blockedShare = sharedWait(primary.map((r) => r.b.wait));
  const blocker = commonBlocker(primary.map((r) => r.b));
  const holder = blocker && slots.get(refKey(issueId(blocker.ref)));
  const block = (r: Block) => {
    const { b, node, external, hot } = r;
    const shared = !grouped.has(r) && !!blocker;
    const closures = read.live && !shared && !blockedShare && closureOnly(b);
    return (
      <FlowRow
        key={issueId(b)}
        i={b}
        n={0}
        facts={closures ? [] : blockedFacts(b, shared)}
        closures={closures}
        hasReasonFact={!closures && !shared && blockedFacts(b, shared).length > 0}
        node={node}
        external={external}
        wait={b.wait}
        sharedAction={shared}
        said={grouped.has(r) || blockedShare?.key === waitKey(b.wait)}
        hot={hot}
        target={node ? targetOf(node) : null}
      />
    );
  };
  const blocked = primary.map(block);
  if (outside.length && reason) {
    blocked.push(<ExternalWork key="outside" items={outside} reason={reason.line}>{outside.map(block)}</ExternalWork>);
  }
  const release = outside.length ? blockedShare?.line.replace(/^All /, "") : blockedShare?.line;
  const skippedShare = sharedWait(skippedRows.map((r) => r.i.wait));
  const openRunCount = (v.runs ?? []).filter(runOpen).length;
  const unread = !live && !filter.on && nothingQueued(v);

  if (fold.folded) {
    const why = !live ? (err ?? "The last read failed.") : fold.joined ? null : `Matching open issues join automatically.${v.launch === "off" ? " Auto-launch is off." : ""}`;
    return (
      <div
        ref={pane}
        className="fq-pane"
        data-read={read.kind}
        data-folded-empty=""
        data-refreshing={read.refreshing ? "" : undefined}
        {...keepFocus}
      >
        {status}
        <div className="fq-folded-bar" data-part="capacity">
          <div className="fq-folded-say" id={FOLDED_LINE} role="status">
            <span className="fq-folded-ico" aria-hidden="true">
              <Icon name="queue" small />
            </span>
            <span className="fq-folded-h">{!live ? "Queue unconfirmed" : fold.joined ? "Nothing was waiting" : "Nothing waiting"}</span>
            {why ? <span className="fq-folded-why">{why}</span> : null}
          </div>
          <div className="fq-folded-meta">
            {fold.joined ? (
              <button type="button" className="ni-btn fq-folded-new" onClick={fold.show}>
                {`Show ${fold.joined} new`}
              </button>
            ) : null}
            {openRunCount ? (
              <button type="button" className="ni-btn" data-quiet="" onClick={() => land("#pane-runs-title")}>
                {`${openRunCount} open ${openRunCount === 1 ? "run" : "runs"}`}
              </button>
            ) : null}
            {routing ? (
              <button type="button" className="ni-btn fq-folded-routing" data-quiet="" data-act="routing" aria-label="Routing: go to Launch routing" onClick={revealRouting}>
                Routing
              </button>
            ) : null}
            <SlotDetails v={v} live={live} />
            {ctl}
          </div>
          {live && otherCap(cap) ? <p className="meta fq-folded-note">{heldSays(cap)}</p> : null}
          <p className="sr" data-part="scope">
            {scopeLine(v, false, 0)}
          </p>
        </div>
      </div>
    );
  }

  return (
    <WaitActs.Provider value={acts}>
    <div ref={pane} className="fq-pane" data-read={read.kind} data-refreshing={read.refreshing ? "" : undefined} {...keepFocus}>
      {status}
      {showErr ? <ErrStrip text={showErr} back={errBack} onClose={() => setClosedErr(showErr)} /> : null}
      <div className="fq-cap" data-part="capacity">
        {ctl}
        <SlotDetails v={v} live={live} />
        {live && otherCap(cap) ? <p className="meta">{heldSays(cap)}</p> : null}
        <p className={`meta${filter.on ? "" : " sr"}`} data-part="scope">
          {scopeLine(v, filter.on, readyRows.length)}
        </p>
        {refused && !refused.key ? (
          <p className="fq-refused" data-part="refused">
            {refused.text}
          </p>
        ) : null}
      </div>
      <div className="fq-strip" {...menuOn}>
        <section className="fq-col" data-col="ready" aria-labelledby="fq-ready-h" data-empty={!v.queue.length && (v.blocked.length || v.skipped.length) ? "" : undefined}>
          <div className="fq-ready-head">
            <h3 className={unread ? "fq-h sr" : "fq-h"} id="fq-ready-h">
              <Mark state={unread ? "idle" : "pr-green"} word="Ready" />
              <span className="fq-why meta">{unknown && !filter.on ? `${waits.length} · Wait reasons unknown` : readyWhy(rows.ready)}</span>
              {filter.on ? <span className="fq-hn num">{filter.count(readyRows.length, v.queue.length)}</span> : null}
            </h3>
            {unknown && filter.on ? (
              <p className="fq-share">Wait reasons unknown for all {waits.length}.</p>
            ) : readyShare && setting && readyRows[0] ? (
              <div className="fq-common">
                <p className="fq-share">{readyShare.line}</p>
                <WaitGo l={{ kind: "setting", key: setting }} row={readyRows[0].i} near={[]} />
              </div>
            ) : readyShare ? (
              <p className="fq-share">{readyShare.line}</p>
            ) : null}
          </div>
          {readyRows.length ? (
            <ol className="fq-list" aria-label="Ready queue">
              {readyRows.map((r) => (
                <FlowRow key={issueId(r.i)} i={r.i} n={r.n} first={r.i !== upNext ? undefined : confirmed ? "live" : "stale"} facts={readyFacts(r.i)} node={r.node} external={r.external} wait={r.wait} sharedAction={!!setting} said={unknown || (!!readyShare && waitKey(r.wait) === readyShare.key)} target={r.node ? targetOf(r.node) : null} />
              ))}
            </ol>
          ) : filter.on && v.queue.length ? (
            <CalmPlate
              kind="filtered"
              size="inline"
              className="fq-empty"
              title="No ready issues match the filter."
              meta={`${v.queue.length} hidden`}
              action={clearFilter}
            />
          ) : unread ? (
            <CalmPlate kind="offline" size="inline" className="fq-empty" title="Nothing was ready at the last read." />
          ) : (
            <CalmPlate
              kind={v.running.length ? "clear" : "empty"}
              size="inline"
              icon="queue"
              className="fq-empty"
              title="No ready issues."
              detail={
                v.running.length
                  ? `${v.running.length} ${v.running.length === 1 ? "ticket" : "tickets"} open.`
                  : undefined
              }
            />
          )}
        </section>
        {v.blocked.length ? (
          <Fold
            col={{
              id: "blocked",
              title: "Blocked by dependency",
              mark: "alert",
              share: blocker && primary[0] ? (
                <>
                  {release}{" "}
                  <WaitGo l={blocker} row={primary[0].b} near={[]} group />
                  {holder ? <>{" "}<SlotBadge slot={holder} /></> : null}
                </>
              ) : release,
              total: v.blocked.length,
              rows: blocked,
            }}
            open={open.blocked}
            onToggle={() => toggle("blocked")}
            filtering={filter.on}
            count={filter.count(blockedRows.length, v.blocked.length)}
          />
        ) : null}
        {v.skipped.length ? (
          <Fold
            col={{
              id: "skipped",
              title: "Skipped",
              mark: "idle",
              share: skippedShare?.line ?? null,
              total: v.skipped.length,
              rows: skippedRows.map((r) => <FlowRow key={issueId(r.i)} i={r.i} n={0} facts={readyFacts(r.i)} node={r.node} external={r.external} wait={r.i.wait} said={!!skippedShare && waitKey(r.i.wait) === skippedShare.key} target={r.node ? targetOf(r.node) : null} />),
            }}
            open={open.skipped}
            onToggle={() => toggle("skipped")}
            filtering={filter.on}
            count={filter.count(skippedRows.length, v.skipped.length)}
          />
        ) : null}
      </div>
      {menu}
    </div>
    </WaitActs.Provider>
  );
}

export const SCOPE_ALL = "every covered repository";

export function scopeLine(v: Pick<FlowView, "queue">, filtering: boolean, shown: number): string {
  const n = v.queue.length;
  const word = n === 1 ? "issue" : "issues";
  return filtering ? `Filtered: ${shown} of ${n} ready ${word} in the flow queue match. The Queue tab counts all ${n}.` : `${n} ready ${word} in the flow queue, from ${SCOPE_ALL}.`;
}

export function ErrStrip({ text, onClose, action = "Close", back }: { text: string; onClose: () => void; action?: string; back?: Back }) {
  const box = useFocusBack<HTMLParagraphElement>(back);
  return (
    <p ref={box} className="ni-err" role="alert">
      <span className="ni-err-text">{text}</span>
      <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
        {action}
      </button>
    </p>
  );
}

export function useFlowShown(): boolean {
  const { board, snap, v } = useFlowData();
  if (!board) return true;
  if (!board.flow) return true;
  return !v || v.enabled || !!snap.error || v.stale === true;
}

export function useFlowSummary(): PaneSummary {
  const { board, snap, v } = useFlowData();
  const read = useFlowRead();
  const filter = useBoardFilter();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    if (!board.flow) return { count: null, text: "Off", urgency: null };
    if (!v) return { count: null, text: snap.error ? "Unread" : "Reading", urgency: null };
    if (!v.enabled) return { count: null, text: "Not enabled", urgency: null };
    const n = v.queue.filter((i) => filter.flowIssue(i, flowPhase(v, i, ["ready"]))).length;
    const count = filter.count(n, v.queue.length);
    if (!read.live) return { count, text: read.syncedAt ? `Last read ${hmAt(read.syncedAt)}` : "Last read", urgency: null };
    return { count, text: slotsShort(v), urgency: null };
  }, [board, snap.error, v, filter, read.live, read.syncedAt]);
}


