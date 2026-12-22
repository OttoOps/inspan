import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { glanceState, type GlanceState } from "./glance";
import { projectNames, workBrief } from "./glanceBrief";
import { glanceRows, initRows, investigations, type GlanceRow, type InitRow, type Investigation } from "./initiatives";
import type { Milestone } from "./movement";
import type { FlowIndex } from "./needs";
import { readSense } from "./sense";
import { healthCtx, minsText, sinceMins, type Dispatch, type TicketGroup } from "./tickets";

export const ISSUE_PROGRESS = "issues:project-progress";
export const groupSignature = (groups: readonly { id: string }[]) => JSON.stringify(groups.map(g => g.id).sort());

export function slotsText(x: InitRow): string {
  return `${x.slots} ${x.slots === 1 ? "slot" : "slots"}${x.watchers ? " + watcher" : ""}`;
}

export function oldestIdle(group: TicketGroup, read: number): string {
  let oldest = -1;
  let label = "";
  for (const r of group.rows) {
    if (r.watcher || r.st !== "idle" || r.cards.length || r.pending.length || r.snoozed.length) continue;
    const elapsed = sinceMins(r.t, read);
    if (elapsed !== null && elapsed > oldest) {
      oldest = elapsed;
      label = r.t.label;
    }
  }
  return oldest < 0 ? "" : `${label} · ${minsText(oldest)}`;
}

export interface ProjectSource {
  board: BoardState;
  d: Dispatch;
  fx: FlowIndex;
  graph: FlowIndex;
  graphStale: boolean;
  read: number;
}

export interface Project extends GlanceRow {
  state: GlanceState;
  short: string;
  why: string;
}

export interface ProjectReading {
  rows: InitRow[];
  inv: Investigation[];
  live: FlowView | null;
}

const STATUS: Record<GlanceState, Pick<InitRow, "mark" | "word">> = {
  moving: { mark: "adv", word: "Advancing" },
  blocked: { mark: "fail", word: "Blocked" },
  stalled: { mark: "pause", word: "Stalled" },
  needs: { mark: "need", word: "Needs you" },
  waiting: { mark: "idle", word: "Waiting" },
  done: { mark: "idle", word: "Completed" },
};

function settle(row: GlanceRow): GlanceRow {
  const state = glanceState(row);
  const status = STATUS[state];
  const kept = row.mark === status.mark;
  const silent = state !== "stalled" || row.stall ? null : row.sig?.kind === "silent" ? row.sig.mins : row.silent;
  return { ...row, ...(kept ? {} : status), silent };
}

export function projectRows(rows: readonly InitRow[], inv: readonly Investigation[], live: FlowView | null, miles?: ReadonlyMap<string, Milestone>): GlanceRow[] {
  return glanceRows(rows, inv, live, miles).map(settle);
}

export const statusText = ({ word, silent }: Pick<InitRow, "word" | "silent">) => word + (silent === null ? "" : `, silent ${minsText(silent)}`);

export function projectCue(x: Project): string {
  if (x.stale) return x.why;
  if (x.state === "blocked" && x.blocker && x.firstWait && !x.stall && x.why.startsWith(x.blocker + " · ")) {
    const [target, ...delay] = x.firstWait.split(" · ");
    if (target && delay.length && x.blocker.startsWith(target + " · ")) return [x.blocker, ...delay].join(" · ");
  }
  if (x.state === "stalled" && x.silent !== null && x.why === `No progress in ${minsText(x.silent)}. Cause unknown.`) return "Cause unknown.";
  if (x.state === "moving" && x.firstWait) return x.firstWait;
  if (x.state === "waiting" && x.nextWake) return `Next wake ${x.nextWake}`;
  return x.why;
}

function projectWhy(row: GlanceRow, name: string): string {
  const why = workBrief(row, name);
  return why === row.word ? "" : why;
}

export function readProjects({ board, d, fx, graph, graphStale, read }: ProjectSource): ProjectReading {
  const ctx = healthCtx(d, fx, board.stallThresholdMins, read);
  const t3Down = board.service?.t3?.connected === false;
  return {
    rows: initRows(d, ctx, true),
    inv: investigations(d, { ...ctx, graph, graphStale, graphGroups: board.flow === true, t3Down }),
    live: board.flow === true && fx.enabled && !graphStale ? fx.view : null,
  };
}

const known = new WeakMap<ProjectSource, ReadonlyMap<string, Project>>();

export function projectsOf(source: ProjectSource): ReadonlyMap<string, Project> {
  const before = known.get(source);
  if (before) return before;
  const { rows: read, inv, live } = readProjects(source);
  const rows = projectRows(read, inv, live);
  const names = projectNames(rows.map((x) => ({ x })), readSense(source.board.sense)?.names);
  const projects = new Map(
    rows.map((x) => {
      const short = names.get(x.id) ?? x.name;
      return [x.id, { ...x, state: glanceState(x), short, why: projectWhy(x, short) }];
    }),
  );
  known.set(source, projects);
  return projects;
}
