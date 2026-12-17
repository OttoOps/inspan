import type { LaunchChoice } from "../api/generated/LaunchChoice";
import type { OverrideRole } from "../api/generated/OverrideRole";
import type { OverrideTarget } from "../api/generated/OverrideTarget";

export function choice(over: Partial<LaunchChoice> = {}): LaunchChoice {
  return {
    mode: "default",
    source: "default",
    provider: null,
    instanceId: null,
    model: null,
    effort: null,
    pool: null,
    mixed: null,
    error: null,
    status: null,
    reason: null,
    reserve: null,
    usageLeft: null,
    ...over,
  };
}

export function role(inherited = choice(), personal?: LaunchChoice): OverrideRole {
  return {
    effective: personal ?? inherited,
    inherited,
    checkedIn: null,
    profiles: [],
    saved: !!personal,
    personal: !personal ? null : personal.pool ? { pool: personal.pool } : { provider: personal.instanceId, model: personal.model },
  };
}

export function target(kind: OverrideTarget["kind"], key: string, over: Partial<OverrideTarget> = {}): OverrideTarget {
  return {
    kind,
    key,
    id: `${kind}:${key}`,
    title: kind === "project" ? key : null,
    label: key,
    repo: kind === "repo" ? key : null,
    projects: [],
    missing: false,
    editable: true,
    problems: [],
    ticket: role(),
    worker: role(),
    overridden: !!(over.ticket?.saved || over.worker?.saved),
    ...over,
  };
}
