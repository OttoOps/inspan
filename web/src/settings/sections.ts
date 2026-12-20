import { FLOW_FORGE } from "../forge";
import {
  CONF_LEGACY,
  CONF_MEMBER_STATE,
  CONF_WAKE,
  copyJson,
  getAt,
  hasOwn,
  isObj,
  overDefaults,
  pathKey,
  sameJson,
  type FieldRef,
  type Json,
  type JsonObj,
  type Path,
  type Section,
} from "./conf";
import type { ConfModel, LiveMember, Provider } from "./model";
import { hm, ymdhm } from "../shell/time";

export interface Option {
  value: string;
  label: string;
}

interface FieldOpts {
  label: string;
  help?: string;
  unit?: string;
  restart?: boolean;
  reset?: boolean;
  presetText?: string;
  resetText?: string;
  resetLabel?: string;
}

interface FieldBase extends FieldOpts {
  uid: string;
  path: Path;
  key: string;
}

export interface Inherit {
  placeholder: string;
  note: string;
}

export interface NumberOpts extends FieldOpts {
  min?: number;
  max?: number;
  step?: number | "any";
  placeholder?: string;
  preset?: number;
  inherit?: Inherit;
}
export interface TextOpts extends FieldOpts {
  placeholder?: string;
}
export interface SelectOpts extends FieldOpts {
  options: readonly (readonly [string | null, string])[];
  preset?: Json;
}
export interface ToggleOpts extends FieldOpts {
  preset?: boolean;
  change?: (on: boolean) => void;
}
export interface LinesOpts extends FieldOpts {
  preset?: Json[];
  placeholder?: string;
  emptyUnset?: boolean;
}
export interface ChecksOpts extends FieldOpts {
  options: readonly string[];
}
export interface ChoiceOpts extends FieldOpts {
  name: string;
  empty: string;
  list: Option[];
  show?: (v: string) => string;
  after?: (v: string) => void;
}
export interface JsonOpts extends FieldOpts {
  empty: Json;
  readOnly?: boolean;
}

export type FieldSpec =
  | (FieldBase & NumberOpts & { kind: "number" })
  | (FieldBase & TextOpts & { kind: "text" })
  | (FieldBase & SelectOpts & { kind: "select" })
  | (FieldBase & ToggleOpts & { kind: "toggle" })
  | (FieldBase & LinesOpts & { kind: "lines" })
  | (FieldBase & ChecksOpts & { kind: "checks" })
  | (FieldBase & ChoiceOpts & { kind: "choice" })
  | (FieldBase & JsonOpts & { kind: "json" });

export type Item =
  | { t: "field"; f: FieldSpec }
  | { t: "slot"; uid: string; keys: string[] }
  | { t: "meta"; text: string; part?: string }
  | { t: "grid"; items: Item[] }
  | { t: "group"; head?: string; items: Item[] }
  | { t: "named"; label: string; items: Item[] }
  | { t: "details"; label: string; effective: () => Json | undefined }
  | { t: "live"; name: string | null; index: number | null }
  | { t: "poolsHead" }
  | { t: "pool"; name: string; used: string[]; renaming: boolean; items: Item[] }
  | { t: "rename"; name: string }
  | { t: "members"; name: string; count: number; list: { index: number; items: Item[] }[] }
  | { t: "addMember"; name: string; count: number }
  | { t: "newPool" };

type Kind = FieldSpec["kind"];

function field<K extends Kind>(sec: Section, kind: K, path: Path, o: Omit<Extract<FieldSpec, { kind: K }>, "uid" | "path" | "key" | "kind">): Item {
  const key = pathKey(path);
  return { t: "field", f: { ...o, kind, path, key, uid: `${sec}|${kind}|${key}` } as FieldSpec };
}

const num = (sec: Section, path: Path, o: NumberOpts) => field(sec, "number", path, o);
const text = (sec: Section, path: Path, o: TextOpts) => field(sec, "text", path, o);
const select = (sec: Section, path: Path, o: SelectOpts) => field(sec, "select", path, o);
const toggle = (sec: Section, path: Path, o: ToggleOpts) => field(sec, "toggle", path, o);
const lines = (sec: Section, path: Path, o: LinesOpts) => field(sec, "lines", path, o);
const checks = (sec: Section, path: Path, o: ChecksOpts) => field(sec, "checks", path, o);
const choice = (sec: Section, path: Path, o: ChoiceOpts) => field(sec, "choice", path, { ...o, reset: false });

function jsonField(sec: Section, path: Path, o: JsonOpts, effective?: { label: string; value: () => Json | undefined }): Item[] {
  const out = [field(sec, "json", path, o)];
  if (effective) out.push({ t: "details", label: effective.label, effective: effective.value });
  return out;
}

function slot(sec: Section, paths: Path[]): Item {
  const keys = paths.map(pathKey);
  return { t: "slot", uid: `${sec}|slot|${keys.join(" ")}`, keys };
}

const meta = (t: string, part?: string): Item => (part ? { t: "meta", text: t, part } : { t: "meta", text: t });
const grid = (...items: (Item | null)[]): Item => ({ t: "grid", items: items.filter((x): x is Item => x !== null) });
const group = (head: string | undefined, ...items: (Item | Item[] | null)[]): Item => {
  const flat = items.flat().filter((x): x is Item => x !== null);
  return head === undefined ? { t: "group", items: flat } : { t: "group", head, items: flat };
};

function launches(m: ConfModel): Item[] {
  const sec = "launches";
  const board = getAt(m.draft ?? undefined, ["board"]);
  const legacy = CONF_LEGACY.filter((k) => hasOwn(board, k) && !(k === "pool" && (board as JsonObj)[k] === null));
  return [
    slot(sec, [...CONF_LEGACY, "askInstanceId", "askPool", "askModel", "askEffort"].map((k) => ["board", k])),
    ...(legacy.length
      ? [meta(`The file sets older ticket keys (${legacy.map((k) => "board." + k).join(", ")}). They apply only while models.ticket is unset. Change or remove them under All keys (JSON).`)]
      : []),
    grid(
      select(sec, ["board", "runtimeMode"], {
        label: "Runtime mode",
        help: "The mode of the threads that ticket launches and asks start.",
        options: [
          ["full-access", "Full access"],
          ["auto", "Auto"],
          ["auto-accept-edits", "Auto-accept edits"],
          ["approval-required", "Approval required"],
          [null, "None, T3 decides"],
        ],
      }),
    ),
  ];
}

function board(): Item[] {
  const sec = "board";
  const n = (key: string, o: NumberOpts) => num(sec, ["board", key], o);
  const remote = (key: string) => ["board", "remote", key];
  return [
    slot(sec, [["board"]]),
    grid(
      n("feed", { label: "Activity feed", unit: "entries", min: 0, help: "Entries kept on the page." }),
      n("settleAfterHours", { label: "Settle after", unit: "hours", min: 0, help: "0 turns auto-settle off." }),
      n("undoSecs", { label: "Undo window", unit: "seconds", min: 1, max: 60, help: "How long a reply or dismiss waits before it is sent." }),
      n("reconcileActiveMinutes", { label: "PR check, merge queued", unit: "minutes", min: 1, help: "From 1 to the idle interval below." }),
      n("reconcileIdleMinutes", { label: "PR check, idle", unit: "minutes", min: 0, help: "0 turns the checks off." }),
      n("askPollSecs", { label: "Ask poll", unit: "seconds", min: 0, help: "How often an open ask is checked. 0 runs as 1." }),
      n("askTimeoutMinutes", { label: "Ask timeout", unit: "minutes", min: 0, help: "How long an ask may run." }),
      select(sec, ["board", "openLinks"], {
        label: "Open thread links in",
        options: [
          ["desktop", "Desktop app"],
          ["tab", "New tab"],
        ],
      }),
      select(sec, ["board", "layout"], {
        label: "Default layout",
        options: [
          ["dispatch", "Dispatch"],
          ["workspace", "Workspace"],
        ],
        help: "A browser opens in this layout when its own Layout, under This browser, is Board default. A browser already open takes a change when it next loads the board.",
      }),
    ),
    group(
      "Remote board",
      meta("Who can reach the board from another device. A change here, revoking a login included, waits for a restart. The full Settings dialog opens remotely only in Tailscale mode, for the logins below. Every other remote board gets the model pickers and This browser."),
      slot(sec, [["board", "remote"]]),
      grid(
        select(sec, remote("mode"), {
          label: "Mode",
          restart: true,
          preset: "off",
          options: [
            ["off", "Off"],
            ["pairing", "Pairing"],
            ["tailscale", "Tailscale"],
          ],
        }),
        text(sec, remote("origin"), {
          label: "Origin",
          restart: true,
          placeholder: "https://board.example.com",
          help: "An https origin with no path. Required unless the mode is Off.",
        }),
        lines(sec, remote("allowUsers"), {
          label: "Allowed Tailscale logins",
          restart: true,
          preset: [],
          help: "One per line. Empty allows only this host's login.",
        }),
        toggle(sec, remote("requirePairing"), { label: "Also require pairing", restart: true, preset: false, help: "Applies in Tailscale mode." }),
        lines(sec, remote("settingsUsers"), {
          label: "Tailscale logins that can open the full Settings",
          restart: true,
          preset: [],
          help: "One per line, each also allowed above. Empty allows only this host's login. Applies in Tailscale mode.",
        }),
      ),
    ),
  ];
}

export function discoveredRepos(m: ConfModel): string[] | null {
  const d = m.models;
  if (!d || d.projectsError || !Array.isArray(d.projects)) return null;
  const seen = new Set<string>();
  const out: string[] = [];
  for (const p of d.projects) {
    const r = p?.remote;
    if (!r?.host || r.host.toLowerCase() !== "github.com" || !r.path) continue;
    const key = r.path.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(r.path);
  }
  return out.sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
}

export function flowReposNote(m: ConfModel): string {
  const explicit = getAt(m.draft ?? undefined, ["flow", "repos"]);
  if (Array.isArray(explicit) && explicit.length) return "Using the explicit repository list below instead of T3 project discovery.";
  const repos = discoveredRepos(m);
  if (repos === null) return `By default, Flow discovers ${FLOW_FORGE.name} repositories from active T3 projects.`;
  if (repos.length) return `Auto-discovering from active T3 projects: ${repos.join(", ")}.`;
  return `Auto-discovering from active T3 projects (no ${FLOW_FORGE.name} remotes found yet).`;
}

function flow(m: ConfModel): Item[] {
  const sec = "flow";
  const at = (...keys: string[]) => ["flow", ...keys];
  const cap = m.shown(["maxTicketsTotal"]);
  const shownCap = typeof cap === "number" ? String(cap) : "";
  const slots: Inherit =
    typeof getAt(m.draft ?? undefined, ["maxActiveWork"]) === "number"
      ? { placeholder: shownCap, note: "Clear it to follow the ticket cap." }
      : { placeholder: shownCap, note: `Unset, so it follows the ticket cap${shownCap ? ` (${shownCap})` : ""}.` };
  return [
    slot(sec, [["flow"]]),
    meta("The Graph tab reads open issues from active T3 projects with no flow block. Set Max open tickets to enable the flow queue and automatic launches. Changes apply on save with no restart."),
    grid(
      select(sec, at("launch"), {
        label: "Launch mode",
        preset: typeof getAt(m.draft ?? undefined, at("maxTickets")) === "number" ? "ask" : "off",
        options: [
          ["ask", "Ask (raise launch card)"],
          ["auto", "Auto (launch automatically)"],
          ["off", "Off (no launches)"],
        ],
        help: "Ask and Auto need Max open tickets of at least 1. Defaults to Ask when Max open tickets is set, otherwise Off.",
      }),
      num(sec, at("maxTickets"), {
        label: "Max open tickets",
        unit: "tickets",
        min: 1,
        placeholder: "Off",
        help: "Enables the flow queue and caps open flow tickets at once (1 or more), never above the execution slots or the ticket cap. Leave blank to keep the queue off.",
      }),
      num(sec, ["maxTicketsTotal"], {
        label: "Ticket cap",
        unit: "tickets",
        min: 1,
        help: "The most tickets open on the board at once, from every launch, flow or not (1 or more). A launch at the cap is refused.",
      }),
      num(sec, ["maxActiveWork"], {
        label: "Execution slots",
        unit: "slots",
        min: 1,
        help: "How much open work the flow runs at once: a ticket takes one slot per unpaused worker, launching ones included (at least one), and a paused ticket or an epic watcher none. From Max open tickets up to the ticket cap.",
        inherit: slots,
      }),
      toggle(sec, at("serializeFileConflicts"), {
        label: "Serialize file conflicts",
        preset: false,
        help: "Hold issues whose touched files overlap an open running ticket, and avoid launching conflicting ready issues at once.",
      }),
    ),
    group(
      "Repositories",
      { t: "meta", text: flowReposNote(m), part: "flow-repos" },
      grid(
        lines(sec, at("repos"), {
          label: "Explicit repositories",
          preset: [],
          emptyUnset: true,
          placeholder: "Discover from T3 projects",
          help: "One owner/name per line. Leave empty to discover from active T3 projects. Setting this list replaces auto-discovery, and two entries can't share a short name.",
        }),
        lines(sec, at("includeRepos"), {
          label: "Include repositories",
          preset: [],
          placeholder: "owner/repo",
          help: "One owner/name per line. Added on top of discovered or explicit repositories.",
        }),
        lines(sec, at("excludeRepos"), {
          label: "Exclude repositories",
          preset: [],
          placeholder: "owner/repo",
          help: "One owner/name per line. Removed from covered repositories; wins over discovery, explicit and include lists.",
        }),
      ),
    ),
    group(
      "Queue filter (opt-in)",
      meta("Optional filter for which open issues enter the flow queue. Leave both blank to include every open issue in covered repositories. Filtered-out issues still appear in the dependency graph."),
      slot(sec, [at("optIn")]),
      grid(
        text(sec, at("optIn", "label"), {
          label: "Opt-in label",
          placeholder: "All open issues",
          help: `Only open issues with this ${FLOW_FORGE.name} label enter the queue, blocked, or skipped lists.`,
        }),
        text(sec, at("optIn", "milestone"), {
          label: "Opt-in milestone",
          placeholder: "Any milestone",
          help: "Only open issues in this milestone (ignoring case) enter the queue. With both set, an issue must match both.",
        }),
      ),
    ),
  ];
}

export function rolesInEffect(m: ConfModel): Json | undefined {
  const all = overDefaults(m.data?.defaults, m.draft ?? undefined);
  const roles = getAt(all, ["roles"]);
  for (const role of Object.values(isObj(roles) ? roles : {})) {
    const children = isObj(role) ? role.children : undefined;
    for (const child of Object.values(isObj(children) ? children : {})) {
      if (!isObj(child)) continue;
      const link = getAt(all, ["link"]);
      for (const [key, from] of [["down", link], ["miss", link], ["stall", link], ["wake", all], ["bodyCap", all]] as const) {
        if (child[key] === undefined || child[key] === null) child[key] = copyJson(getAt(from, [key])) ?? null;
      }
    }
  }
  return roles;
}

function links(m: ConfModel): Item[] {
  const sec = "links";
  const n = (path: Path, o: NumberOpts) => num(sec, path, o);
  return [
    slot(sec, [["link"]]),
    grid(
      n(["link", "down"], { label: "Down", unit: "minutes", min: 1, help: "Idle time before a nudge. 1 or more." }),
      n(["link", "miss"], { label: "Miss", unit: "nudges", min: 1, help: "Unanswered nudges before an escalation. 1 or more." }),
      n(["link", "stall"], { label: "Stall", unit: "minutes", min: 1, help: "Busy time with nothing sent before the parent hears of it. More than Down." }),
      n(["bodyCap"], { label: "Wake body cap", unit: "characters", min: 0, help: "Characters of a wake sent inline." }),
      n(["replyCap"], { label: "Reply body cap", unit: "characters", min: 0, help: "Characters of a reply sent inline." }),
      n(["digestLines"], { label: "Digest", unit: "lines", min: 0, help: "Note lines that ride on the next wake." }),
    ),
    checks(sec, ["wake"], { label: "Kinds that wake the receiver", options: CONF_WAKE, help: "Other kinds are stored as notes." }),
    group(
      undefined,
      jsonField(
        sec,
        ["roles"],
        {
          label: "Roles (JSON)",
          empty: {},
          help: "Only what the file overrides. Objects merge over the defaults and a list replaces the whole list, so copy a list from the roles in effect before you change it.",
        },
        { label: "Roles in effect", value: () => rolesInEffect(m) },
      ),
    ),
  ];
}

function runtime(): Item[] {
  const sec = "runtime";
  const n = (key: string, o: NumberOpts) => num(sec, [key], o);
  return [
    grid(
      n("watcherIntervalSecs", { label: "Watcher interval", unit: "seconds", min: 0, help: "Less than 5 runs as 5." }),
      n("maxHoldMinutes", { label: "Longest wake hold", unit: "minutes", min: 0, step: "any", help: "How long a wake to a busy thread waits." }),
      n("limitHoldMinutes", { label: "Usage limit hold", unit: "minutes", min: 1, max: 10080, help: "From 1 to 10080, which is a week." }),
      n("cpuBudgetMs", { label: "CPU per run", unit: "ms", min: 0, help: "JavaScript CPU time. Waits don't count." }),
      n("defaultTimeoutMs", { label: "Default timeout", unit: "ms", min: 0, help: "Runs as at least 100 and at most the longest timeout." }),
      n("maxTimeoutMs", { label: "Longest timeout", unit: "ms", min: 100, help: "100 or more." }),
      n("maxConcurrentRuns", { label: "Runs at once", unit: "runs", min: 1, restart: true, help: "Each can use 64 MB. On Linux, raise the unit's memory limits with it." }),
      n("runQueueMs", { label: "Wait for a free run", unit: "ms", min: 0 }),
      toggle(sec, ["updateCheck"], { label: "Check for updates" }),
    ),
  ];
}

function upstreams(): Item[] {
  const sec = "upstreams";
  return [
    lines(sec, ["deny"], { label: "Denied T3 tools", help: "One tool per line. Scripts can't call these. A change applies as soon as you save." }),
    group(
      undefined,
      jsonField(sec, ["upstreams"], {
        label: "Upstreams (JSON)",
        restart: true,
        empty: [],
        help: "A list of MCP servers. A stdio upstream is a command the service runs. Write a secret as ${env:NAME} or ${file:path}.",
      }),
    ),
  ];
}

export const TYPESAFE_REGIONS = [
  ["https://api.typesafe.ai", "Any region"],
  ["https://api.us.typesafe.ai", "United States only, at 1.1 times the rate"],
] as const;

export const DECISION_PROVIDERS = [
  ["off", "Off"],
  ["typesafe", "Hosted (TypeSafe Jev)"],
  ["unridden", "Local (Unridden)"],
] as const;

function followedProvider(conf: Json | undefined): string {
  return getAt(conf, ["typesafe", "enabled"]) === true ? "typesafe" : "off";
}

function withProvider(conf: Json | undefined): Json | undefined {
  if (!isObj(conf)) return conf;
  const set = isObj(conf.decisions) ? conf.decisions : {};
  if (typeof set.provider === "string") return conf;
  return { ...conf, decisions: { ...set, provider: followedProvider(conf) } };
}

function decisions(m: ConfModel): Item[] {
  const sec = "decisions";
  const hosted = followedProvider(m.draft ?? undefined) === "typesafe";
  return [
    slot(sec, [["decisions"]]),
    meta("Which model answers the board's bounded questions, with no thread. A change applies on save, with no restart."),
    grid(
      select(sec, ["decisions", "provider"], {
        label: "Provider",
        preset: null,
        options: [[null, `Follow TypeSafe's Enabled switch (now ${hosted ? "Hosted" : "Off"})`], ...DECISION_PROVIDERS],
        help: "Hosted sends each question to TypeSafe and needs TypeSafe enabled. Local runs on the machine running inspan, never sends the TypeSafe key, and never falls back to TypeSafe; until Unridden is installed, a decision reports it unavailable. Pick Off to keep the board off even when TypeSafe is on for agents.",
      }),
      toggle(sec, ["decisions", "activity"], {
        label: "Label current activity",
        preset: false,
        help: "Label new and saved progress notes in Activity and Issues in progress. This includes all retained notes from closed tickets. It also asks why a quiet ticket waits when only the free text of its or its workers' open waits explains it, sending just those words, and Glance shows the answer as inferred. Hosted can bill for each eligible note without a saved decision for the selected model version and rubric, and once for each open wait's words after every restart or settings change. Changing models can incur new charges for previously labeled notes.",
      }),
      toggle(sec, ["decisions", "replies"], {
        label: "Check ambiguous card replies",
        preset: false,
        help: "Before a free-text reply answers a card or relaunches a finished ticket, ask the decision provider whether it asks, comments or decides, for about a second at most. Buttons, Discuss and, on cards with a ticket, hold and merge words never ask. When off, failed or slow, the board's own rules apply. Hosted bills each check.",
      }),
      toggle(sec, ["decisions", "ask"], {
        label: "Answer common Ask questions on the board",
        preset: false,
        help: "Answers what needs you, which pull requests have failing checks, and how much room you have from the board's own data, with no thread. Only the question goes to the provider, to pick which of these it asks. Anything else, a request to do something, or an unclear answer starts a thread as before.",
      }),
      toggle(sec, ["decisions", "launch"], {
        label: "Suggest Launch projects",
        preset: false,
        help: "Before a Launch line that names one issue number goes to the board model's thread, ask which of your projects it means and show the suggestion for you to confirm. Hosted can bill once for each launch that has such a line. Off: those lines go to the thread as before.",
      }),
    ),
  ];
}

function typesafe(): Item[] {
  const sec = "typesafe";
  const at = (key: string) => ["typesafe", key];
  return [
    slot(sec, [["typesafe"]]),
    meta("Lets inspan ask TypeSafe's Jev model a bounded question without starting a thread. Each question's content leaves this machine. A change applies on save, with no restart."),
    grid(
      toggle(sec, at("enabled"), { label: "Enabled", preset: false, help: "Off: inspan sends nothing to TypeSafe." }),
      toggle(sec, at("sandbox"), { label: "Agent access", preset: false, help: "Lets agents' execute code call typesafe.ask, billed to this key. Works only while TypeSafe is enabled." }),
      lines(sec, at("reviewDuplicates"), { label: "Duplicate review findings", preset: [], placeholder: "owner/repo", help: "One owner/name per line. For these repositories only, the review loop sends redacted pairs of review findings to suggest repeats for the worker to confirm. Empty: nothing is sent. Works only while TypeSafe is enabled." }),
      text(sec, at("model"), { label: "Model", placeholder: "jev-1.16.0", help: "A versioned ID such as jev-1.16.0 pins the model. An alias such as jev-latest follows it." }),
      select(sec, at("baseUrl"), { label: "Region", options: TYPESAFE_REGIONS, help: "The US-only endpoint keeps processing in the United States." }),
      num(sec, at("timeoutSecs"), { label: "Timeout", unit: "seconds", min: 1, max: 300, help: "The longest a whole call may take, retries included. From 1 to 300." }),
    ),
  ];
}

function allKeys(m: ConfModel): Item[] {
  return jsonField(
    "json",
    [],
    {
      label: "The file",
      reset: false,
      empty: {},
      readOnly: m.otherBad() !== undefined,
      help: "Only what the file sets. Remove a key to return it to its default. maxConcurrentRuns, upstreams, board.remote and harness need a restart. Everything else applies on save.",
    },
    { label: "Every key, with defaults", value: () => withProvider(overDefaults(m.data?.defaults, m.draft ?? undefined)) },
  );
}

function unique(values: (string | null | undefined)[]): Option[] {
  return [...new Set(values.filter((v): v is string => !!v))].map((v) => ({ value: v, label: v }));
}

function efforts(providers: Provider[], model: Json | undefined): Option[] {
  return unique(providers.flatMap((p) => (p.models ?? []).filter((x) => x.id === model).flatMap((x) => x.efforts ?? [])));
}

function instanceReserve(m: ConfModel, id: Json | undefined): number | null {
  const v = typeof id === "string" && id ? getAt(m.draft ?? undefined, ["instances", id, "reserve"]) : undefined;
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

function inheritedReserve(m: ConfModel, id: Json | undefined, overridden: boolean): Inherit {
  const v = instanceReserve(m, id);
  const from = v === null ? "0%, as no instance default is set" : `${v}% from instance ${m.instanceName(typeof id === "string" ? id : "")}`;
  return { placeholder: String(v === null ? 0 : v), note: (overridden ? "Overrides " : "Unset, so it inherits ") + from + "." };
}

export function instanceIds(m: ConfModel): string[] {
  const keys = (file: Json | undefined) => {
    const all = getAt(file, ["instances"]);
    return isObj(all) ? Object.keys(all) : [];
  };
  const draft = getAt(m.draft ?? undefined, ["instances"]);
  if (draft !== undefined && !isObj(draft)) return [];
  return [...new Set([...m.providers().map((p) => p.id), ...keys(m.base ?? undefined), ...keys(m.draft ?? undefined)])].filter(
    (id) => typeof id === "string" && id,
  );
}

export function sharedNamesHint(m: ConfModel): string {
  const shared = m.models?.sharedInstanceNames ?? [];
  if (!shared.length) return "";
  const names = shared.map((n) => "“" + n + "”").join(", ");
  return (
    (shared.length === 1 ? "Two or more instances share the name " : "Instances share the names ") +
    names +
    ", so their labels add the driver and home folder. Rename one of them in T3 to tell them apart."
  );
}

function instances(m: ConfModel): Item {
  const sec = "pools";
  const all = getAt(m.draft ?? undefined, ["instances"]);
  const head = [
    meta(
      "The share of each instance's usage, from 0 to 100, that pool launches leave for work that names the instance directly. " +
        "A pool member on the instance inherits it unless the member sets its own reserve.",
    ),
    slot(sec, [["instances"]]),
  ];
  const ids = instanceIds(m);
  if (all !== undefined && !isObj(all)) return group("Instance reserves", head, meta("instances is not an object. Fix it under All keys (JSON)."));
  if (!ids.length) return group("Instance reserves", head, meta("No instances yet. The instances T3 lists show here."));
  const hint = sharedNamesHint(m);
  return group(
    "Instance reserves",
    head,
    hint ? meta(hint, "shared-names") : null,
    grid(
      ...ids.map((id) => {
        const label = m.instanceName(id);
        const entry = getAt(all, [id]);
        if (entry !== undefined && !isObj(entry)) {
          return { t: "named", label, items: [slot(sec, [["instances", id]]), meta("This instance's entry is not an object. Fix it under All keys (JSON).")] } satisfies Item;
        }
        return num(sec, ["instances", id, "reserve"], { label, unit: "%", min: 0, max: 100, step: "any", preset: 0 });
      }),
    ),
  );
}

function member(m: ConfModel, name: string, pool: JsonObj, value: Json, i: number): Item[] {
  const sec = "pools";
  const list = ["pools", name, "members"];
  const at = (key: string) => [...list, String(i), key];
  const who = `member ${i + 1} of ${name}`;
  const s = slot(sec, [[...list, String(i)]]);
  if (!isObj(value)) return [s, meta("This member is not an object. Fix it under All keys (JSON).")];
  const mixed = pool.mixed === true;
  const draftAt = (path: Path) => getAt(m.draft ?? undefined, path);
  const provider = () => m.providers().filter((p) => p.id === draftAt(at("instanceId")));
  const driver = () => (mixed ? null : draftAt(["pools", name, "driver"]));
  return [
    s,
    grid(
      choice(sec, at("instanceId"), {
        label: "Instance",
        name: "Instance of " + who,
        empty: "Choose an instance",
        show: (v) => m.instanceName(v),
        list: m
          .providers()
          .filter((p) => !driver() || p.driver === driver())
          .map((p) => ({ value: p.id, label: m.instanceName(p.id) })),
        after: () => {
          const p = provider()[0];
          if (!mixed && !driver() && p?.driver) m.set(["pools", name, "driver"], p.driver);
        },
      }),
      mixed
        ? choice(sec, at("model"), {
            label: "Model",
            name: "Model of " + who,
            empty: "Choose a model",
            list: unique(provider().flatMap((p) => (p.models ?? []).map((x) => x.id))),
          })
        : null,
      mixed
        ? choice(sec, at("effort"), {
            label: "Effort",
            name: "Effort of " + who,
            empty: "Default",
            list: efforts(provider(), draftAt(at("model"))),
          })
        : null,
      num(sec, at("weight"), { label: "Weight", min: 1, preset: 1, reset: false, help: "Share of launches. 1 or more." }),
      num(sec, at("reserve"), {
        label: "Reserve",
        unit: "%",
        min: 0,
        max: 100,
        step: "any",
        help: "Held for direct work. From 0 to 100.",
        presetText: "Inherited",
        resetText: "Inherit",
        resetLabel: `Clear the reserve of ${who} so it inherits its instance's`,
        inherit: inheritedReserve(m, draftAt(at("instanceId")), draftAt(at("reserve")) !== undefined),
      }),
      num(sec, at("cost"), { label: "Cost", min: 0, step: "any", preset: 1, reset: false, help: "Read by cheapest. 0 or more." }),
    ),
  ];
}

function poolItem(m: ConfModel, name: string): Item {
  const sec = "pools";
  const path = ["pools", name];
  const pool = getAt(m.draft ?? undefined, path);
  const d = m.models;
  const origin = m.poolOrigin(name);
  const used = (
    [
      ["ticket", "Ticket launches use this pool"],
      ["ask", "The ask box uses this pool"],
    ] as const
  )
    .filter(([which]) => d?.[which]?.mode === "pool" && d[which]?.pool === origin)
    .map(([, label]) => label);
  const renaming = m.renaming === name;
  const items: Item[] = [];
  if (renaming) items.push({ t: "rename", name });
  items.push(slot(sec, [path]));
  if (!isObj(pool)) {
    items.push(meta("This pool is not an object. Fix it under All keys (JSON)."));
    return { t: "pool", name, used, renaming, items };
  }
  const mixed = pool.mixed === true;
  const drivers = () => m.providers().filter((p) => p.driver === getAt(m.draft ?? undefined, [...path, "driver"]));
  items.push(
    { t: "live", name, index: null },
    grid(
      toggle(sec, [...path, "mixed"], {
        label: "Mixed drivers",
        preset: false,
        reset: false,
        help: "On: each member has its own model and effort. Switching off keeps the first member's.",
        change: (on) => m.setMixed(name, on),
      }),
      mixed ? null : choice(sec, [...path, "driver"], { label: "Driver", name: "Driver of " + name, empty: "Choose a driver", list: unique(m.providers().map((p) => p.driver)) }),
      mixed
        ? null
        : choice(sec, [...path, "model"], {
            label: "Model",
            name: "Model of " + name,
            empty: "Choose a model",
            list: unique(drivers().flatMap((p) => (p.models ?? []).map((x) => x.id))),
          }),
      mixed
        ? null
        : choice(sec, [...path, "effort"], {
            label: "Effort",
            name: "Effort of " + name,
            empty: "Default",
            list: efforts(drivers(), getAt(m.draft ?? undefined, [...path, "model"])),
          }),
      select(sec, [...path, "strategy"], {
        label: "Strategy",
        preset: "weighted",
        reset: false,
        options: [
          ["weighted", "Weighted"],
          ["priority", "Priority, in member order"],
          ["cheapest", "Cheapest"],
          ["headroom", "Headroom, most usage left"],
        ],
      }),
      select(sec, [...path, "moveOnLimit"], {
        label: "On a usage limit",
        preset: "ask",
        reset: false,
        options: [
          ["ask", "Ask to move the thread"],
          ["auto", "Move it"],
          ["never", "Leave it"],
        ],
      }),
    ),
  );
  const list = [...path, "members"];
  items.push(slot(sec, [list]));
  const members = Array.isArray(pool.members) ? pool.members : null;
  if (pool.members !== undefined && !members) {
    items.push(meta("members is not a list. Fix it under All keys (JSON)."));
    return { t: "pool", name, used, renaming, items };
  }
  const count = members ? members.length : 0;
  items.push(
    { t: "members", name, count, list: (members ?? []).map((v, i) => ({ index: i, items: member(m, name, pool, v, i) })) },
    { t: "addMember", name, count },
  );
  return { t: "pool", name, used, renaming, items };
}

function pools(m: ConfModel): Item[] {
  const sec = "pools";
  const s = slot(sec, [["pools"]]);
  const all = getAt(m.draft ?? undefined, ["pools"]);
  if (all !== undefined && !isObj(all)) return [s, meta("pools is not an object. Fix it under All keys (JSON).")];
  const names = Object.keys(all ?? {});
  return [
    s,
    { t: "poolsHead" },
    ...(names.length ? [] : [meta("No pools yet.")]),
    ...names.map((name) => poolItem(m, name)),
    { t: "newPool" },
    instances(m),
  ];
}

export function buildSection(m: ConfModel, sec: Section): Item[] {
  if (sec === "workflow" || sec === "browser" || sec === "themes" || !m.draft) return [];
  switch (sec) {
    case "launches":
      return launches(m);
    case "pools":
      return pools(m);
    case "board":
      return board();
    case "flow":
      return flow(m);
    case "links":
      return links(m);
    case "runtime":
      return runtime();
    case "upstreams":
      return upstreams();
    case "decisions":
      return decisions(m);
    case "typesafe":
      return typesafe();
    case "json":
      return allKeys(m);
  }
}

export interface SectionField extends FieldRef {
  spec?: FieldSpec;
  group?: string;
}

export function collectFields(sec: Section, items: readonly Item[]): SectionField[] {
  const out: SectionField[] = [];
  const walk = (list: readonly Item[], group?: string) => {
    for (const it of list) {
      if (it.t === "field") out.push({ key: it.f.key, sec, uid: it.f.uid, slot: false, spec: it.f, group });
      else if (it.t === "slot") for (const key of it.keys) out.push({ key, sec, uid: it.uid, slot: true });
      else if (it.t === "grid") walk(it.items, group);
      else if (it.t === "group") walk(it.items, it.head);
      else if (it.t === "named") walk(it.items, it.label);
      else if (it.t === "pool") walk(it.items, it.name);
      else if (it.t === "members") for (const x of it.list) walk(x.items, `${it.name} · Member ${x.index + 1}`);
    }
  };
  walk(items);
  return out;
}

function memberReason(x: LiveMember): string {
  const r = x.reason ?? "";
  return /^limited until /.test(r) && Date.parse(x.limitedUntil ?? "") ? "limited until " + hm(x.limitedUntil, x.limitedUntilLocal) : r;
}

export interface LiveLine {
  text: string;
  tone: string | null;
}

export function liveLine(m: ConfModel, name: string | null, index: number | null): LiveLine {
  let text = "";
  let tone: string | null = null;
  if (name === null) {
    const d = m.models;
    const choices = d?.capabilitiesError ? "T3 didn't list choices, so type the values: " + d.capabilitiesError : m.modelsError;
    text = [m.liveError || (m.live ? `States as of ${m.liveAt}, refreshed every 20 seconds.` : "Checking member states..."), choices]
      .filter(Boolean)
      .join(" ");
    if (m.liveError || choices) tone = "bad";
    return { text, tone };
  }
  if (!m.live) return { text, tone };
  const origin = m.poolOrigin(name);
  const running = m.live.find((p) => p.pool === origin);
  const draft = getAt(m.draft ?? undefined, ["pools", name]);
  if (index === null) {
    const notes: string[] = [];
    if (origin !== name) notes.push(`Renamed from ${origin}.`);
    if (!running) notes.push("Not in the running config yet.");
    else {
      if (running.error) {
        notes.push(running.error);
        tone = "bad";
      }
      notes.push(...(running.warnings ?? []));
      if (!tone && notes.length) tone = "wait";
    }
    if (!sameJson(getAt(m.base ?? undefined, ["pools", origin]), draft)) notes.push("Edited. The states show the running pool until you save.");
    return { text: notes.join(" "), tone };
  }
  const id = getAt(draft, ["members", String(index), "instanceId"]);
  const x = running?.members?.find((y) => y.instanceId === id);
  if (!x) return { text: running && id ? "Not in the running pool" : "", tone };
  const [word, kind] = CONF_MEMBER_STATE[x.state ?? ""] ?? ["State unknown", null];
  text = [
    x.reason ? word + ": " + memberReason(x) : word,
    x.limitReason,
    typeof x.running === "number" ? `${x.running} running` : "",
    typeof x.usageLeft === "number"
      ? `${x.usageLeft}% left` + (x.usageResetsAt || x.usageResetsAtLocal ? ", resets " + ymdhm(x.usageResetsAt, x.usageResetsAtLocal) : "")
      : "",
  ]
    .filter(Boolean)
    .join(" · ");
  return { text, tone: kind };
}

export function renameNote(m: ConfModel, name: string): string {
  const d = m.models;
  const origin = m.poolOrigin(name);
  const repos = [...(d?.repoOverrides ?? []), ...(d?.workerRepoOverrides ?? [])]
    .filter((o) => o.mode === "pool" && o.pool === origin)
    .map((o) => o.title || o.repo || o.projectId);
  return repos.length ? `Also named in a repository's own workflow config, which Save doesn't change: ${unique(repos).map((o) => o.value).join(", ")}.` : "";
}
