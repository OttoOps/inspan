import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { glanceState, type GlanceState } from "./glance";
import { projectNames, workBrief } from "./glanceBrief";
import { glanceRows, initRows, investigations, type GlanceRow, type InitRow, type Investigation } from "./initiatives";
import type { Milestone } from "./movement";
import type { FlowIndex } from "./needs";
import { healthCtx, minsText, type Dispatch } from "./tickets";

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
  const names = projectNames(rows.map((x) => ({ x })));
  const projects = new Map(rows.map((x) => [x.id, { ...x, state: glanceState(x), why: projectWhy(x, names.get(x.id) ?? x.name) }]));
  known.set(source, projects);
  return projects;
}
