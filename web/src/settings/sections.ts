import { FLOW_FORGE } from "../forge";
import { plain } from "../panes/markdown";
import { SHORTCUTS, type Destination } from "./search";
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
  more?: { label: string; text: string; keywords?: string };
  related?: { label: string; to: Destination };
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
  segmented?: boolean;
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
  | { t: "meta"; text: string; part?: string; link?: { label: string; field: string } }
  | { t: "grid"; items: Item[] }
  | { t: "fold"; head: string; summary: string; items: Item[]; expanded?: boolean; anchor?: string }
  | { t: "named"; label: string; items: Item[] }
  | { t: "details"; label: string; effective: () => Json | undefined }
  | { t: "poolsHead"; hasPools: boolean }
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
function fold(head: string, summary: string, ...items: (Item | Item[])[]): Extract<Item, { t: "fold" }> {
  return { t: "fold", head, summary, items: items.flat() };
}

function count(value: Json | undefined): number {
  return Array.isArray(value) ? value.length : 0;
}

function amount(value: Json | undefined, unit: string, other = unit): string {
  return typeof value === "number" ? `${value} ${value === 1 ? unit : other}` : "";
}

function together(...values: string[]): string {
  return values.filter(Boolean).join(" · ");
}

function permissionHelp(mode: Json | undefined): string {
  switch (mode) {
    case "full-access":
      return "Commands and file edits can run without approval.";
    case "auto":
      return "The provider reviews actions automatically and may ask before proceeding.";
    case "auto-accept-edits":
      return "File edits are approved automatically. Commands may still need approval.";
    case "approval-required":
      return "Expect approval requests for commands and file changes.";
    case null:
    case undefined:
      return "T3 chooses the permissions for each new thread.";
    default:
      return "This mode comes from your configuration file.";
  }
}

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
        label: "Launch permissions",
        help: `For new Ticket and Ask threads. ${permissionHelp(m.shown(["board", "runtimeMode"]))} Use Save settings to apply.`,
        related: { label: "Choose when Flow launches issues", to: { sec: "flow", field: "flow.launch", label: "Launch mode" } },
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

function board(m: ConfModel): Item[] {
  const sec = "board";
  const value = (key: string) => m.shown(["board", key]);
  const idle = value("reconcileIdleMinutes");
  const settle = value("settleAfterHours");
  const poll = value("askPollSecs");
  const n = (key: string, o: NumberOpts) => num(sec, ["board", key], o);
  return [
    slot(sec, [["board"]]),
    grid(
      select(sec, ["board", "layout"], {
        label: "Default layout",
        segmented: true,
        options: [
          ["dispatch", "Dispatch"],
          ["workspace", "Workspace"],
        ],
        help: "Applies on reload to browsers using the board default.",
        related: { label: "Change only this browser", to: SHORTCUTS.layout },
      }),
      select(sec, ["board", "openLinks"], {
        label: "Open thread links in",
        segmented: true,
        options: [
          ["desktop", "Desktop app"],
          ["tab", "New tab"],
        ],
      }),
      n("undoSecs", { label: "Undo window", unit: "seconds", min: 1, max: 60, help: "Allow 1 to 60 seconds to undo a reply or dismissal." }),
      n("feed", { label: "Activity feed", unit: "entries", min: 0, help: "Recent entries kept on the board." }),
    ),
    fold(
      "Move to Settled",
      settle === 0 ? "Never" : amount(settle, "hour", "hours"),
      grid(n("settleAfterHours", { label: "Settle after", unit: "hours", min: 0, help: "Move finished tickets and closed questions to Settled. Set to 0 to keep them in view." })),
    ),
    fold(
      "Pull request checks",
      idle === 0 ? "Off" : together(amount(value("reconcileActiveMinutes"), "min queued"), amount(idle, "min idle")),
      grid(
        n("reconcileActiveMinutes", { label: "PR check, merge queued", unit: "minutes", min: idle === 0 ? 0 : 1, help: "Check at least as often as when idle. Minimum 1 minute when checks are on." }),
        n("reconcileIdleMinutes", { label: "PR check, idle", unit: "minutes", min: 0, help: "Set to 0 to turn off checks." }),
      ),
    ),
    fold(
      "Ask timing",
      together(amount(poll === 0 ? 1 : poll, "s poll"), amount(value("askTimeoutMinutes"), "min timeout")),
      grid(
        n("askPollSecs", { label: "Ask poll", unit: "seconds", min: 0, help: "How often to check an open question. The shortest interval is 1 second." }),
        n("askTimeoutMinutes", { label: "Ask timeout", unit: "minutes", min: 0, help: "How long a question can run." }),
      ),
    ),
  ];
}

function access(m: ConfModel): Item[] {
  const sec = "access";
  const remote = (key: string) => ["board", "remote", key];
  const mode = m.shown(remote("mode"), "off");
  const tailscale = mode === "tailscale";
  const allowed = count(m.shown(remote("allowUsers")));
  const editors = count(m.shown(remote("settingsUsers")));
  const loginSummary = together(
    allowed ? amount(allowed, "allowed login", "allowed logins") : "Host login only",
    editors ? amount(editors, "settings login", "settings logins") : "Host manages settings",
    m.shown(remote("requirePairing")) ? "Pairing required" : "",
  );
  return [
    slot(sec, [["board", "remote"]]),
    meta("Access changes need a restart after saving. Removed users keep access until then.", "restart"),
    grid(
      select(sec, remote("mode"), {
        label: "Remote access mode",
        segmented: true,
        preset: "off",
        options: [
          ["off", "Off"],
          ["pairing", "Pairing"],
          ["tailscale", "Tailscale"],
        ],
        help: mode === "pairing"
          ? "Paired devices can use the board and change launch models and themes. Only Tailscale supports full settings access."
          : tailscale
            ? "Choose who can open the board and who can edit all settings below."
            : "No remote access. Only Tailscale supports full settings access.",
      }),
      text(sec, remote("origin"), {
        label: "Board origin",
        placeholder: "https://board.example.com",
        help: "Enter an HTTPS origin without a path. Required when remote access is on.",
      }),
    ),
    {
      ...fold(
        "Tailscale permissions",
        tailscale ? loginSummary : "Inactive in this mode",
        meta(tailscale
          ? "Only allowed logins with full access can edit service settings. Other remote users get launch models, browser preferences and themes."
          : "These permissions only apply in Tailscale mode. You can save them now for later."),
        grid(
          lines(sec, remote("allowUsers"), {
            label: "Allowed Tailscale logins",
            preset: [],
            help: "Who can open the board. Enter one login per line. An empty list allows only this host’s login.",
          }),
          toggle(sec, remote("requirePairing"), { label: "Also require pairing", preset: false, help: "Ask allowed Tailscale users to pair each device." }),
          lines(sec, remote("settingsUsers"), {
            label: "Full settings access",
            preset: [],
            help: "Enter one allowed Tailscale login per line. An empty list limits full Settings to this host’s login.",
          }),
        ),
      ),
      expanded: tailscale || undefined,
    },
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

export function flowLimits(m: ConfModel) {
  const max = getAt(m.draft ?? undefined, ["flow", "maxTickets"]);
  const cap = m.shown(["maxTicketsTotal"]);
  const active = getAt(m.draft ?? undefined, ["maxActiveWork"]);
  const preset = typeof max === "number" ? "ask" : "off";
  const mode = m.shown(["flow", "launch"], preset);
  const invalid = [max, cap, active].some((v) => v != null && (typeof v !== "number" || !Number.isInteger(v) || v < 1))
    || ["flow.maxTickets", "maxTicketsTotal", "maxActiveWork"].some((key) => m.bad.has(key))
    || m.flowLimitProblems().length > 0;
  return { max, cap, active, mode, preset, invalid };
}

function launchHelp(mode: Json | undefined, max: Json | undefined): string {
  switch (mode) {
    case "auto":
      return "Launch ready issues without asking. Check your repositories and filters before saving.";
    case "ask":
      return "Confirm individual issues first. Issues in a Flow run still launch automatically.";
    case "off":
      return max == null ? "The queue is off. Set a ticket limit to turn it on." : "Keep the queue visible. Flow stops launching issues, including those in runs. Clear the ticket limit to hide the queue.";
    default:
      return "Check the launch mode before saving.";
  }
}

function slotRange(min: Json | undefined, cap: Json | undefined): string {
  if (typeof min !== "number" || !Number.isInteger(min) || min < 1 ||
      typeof cap !== "number" || !Number.isInteger(cap) || cap < min) return "Parallel work, up to the ticket cap.";
  if (min === cap) return `Both limits match. Use ${amount(cap, "slot", "slots")}.`;
  return `Set between ${min} and ${cap} slots for parallel work.`;
}

function flow(m: ConfModel): Item[] {
  const sec = "flow";
  const at = (...keys: string[]) => ["flow", ...keys];
  const { max, cap, active, mode, preset, invalid } = flowLimits(m);
  const shownCap = typeof cap === "number" ? String(cap) : "";
  const explicit = count(m.shown(at("repos")));
  const include = count(m.shown(at("includeRepos")));
  const exclude = count(m.shown(at("excludeRepos")));
  const repos = together(explicit ? `${explicit} specified` : "From active T3 projects", include ? `${include} added` : "", exclude ? `${exclude} excluded` : "");
  const label = m.shown(at("optIn", "label"));
  const milestone = m.shown(at("optIn", "milestone"));
  const filter = together(
    typeof label === "string" && label ? `Label “${label}”` : "",
    typeof milestone === "string" && milestone ? `Milestone “${milestone}”` : "",
  );
  const slots: Inherit =
    typeof active === "number"
      ? { placeholder: shownCap, note: "Clear it to follow the ticket cap." }
      : { placeholder: shownCap, note: `Unset, so it follows the ticket cap${shownCap ? ` (${shownCap})` : ""}.` };
  return [
    slot(sec, [["flow"]]),
    grid(
      select(sec, at("launch"), {
        label: "Launch mode",
        segmented: true,
        preset,
        options: [
          ["off", "Off"],
          ["ask", "Ask first"],
          ["auto", "Automatic"],
        ],
        help: launchHelp(mode, max),
      }),
      num(sec, at("maxTickets"), {
        label: "Flow ticket limit",
        unit: "tickets",
        min: 1,
        placeholder: "Off",
        help: invalid ? "Check the ticket and execution limits before saving."
          : typeof max === "number" && typeof cap === "number"
            ? `Flow can use ${max} of ${cap} tickets. A ticket you launch by hand counts toward the ${max} only when its issue is in the flow.`
            : "Limits how many open tickets come from Flow.",
      }),
      num(sec, at("idleReleaseMinutes"), {
        label: "Release idle slots after",
        unit: "minutes",
        min: 0,
        preset: 120,
        help: "A ticket with nothing running in it or its open workers for this long frees its flow and execution slots, even while it waits on you. It takes them back when it runs. Use 0 to keep them.",
      }),
    ),
    fold(
      "Ticket cap & execution slots",
      together(amount(cap, "ticket total", "tickets total"), amount(active ?? cap, "slot", "slots"), active == null ? "Follows cap" : ""),
      grid(
        num(sec, ["maxTicketsTotal"], {
          label: "Ticket cap",
          unit: "tickets",
          min: 1,
          help: "Includes manual launches. Epic watchers don’t count.",
        }),
        num(sec, ["maxActiveWork"], {
          label: "Execution slots",
          unit: "slots",
          min: 1,
          help: slotRange(max, cap),
          more: { label: "How slots are counted", text: "Each active ticket uses at least one slot, then one per unpaused worker including those still launching. Paused tickets, epic watchers and tickets past the idle limit use none." },
          inherit: slots,
        }),
      ),
    ),
    fold(
      "File conflicts",
      m.shown(at("serializeFileConflicts")) ? "Wait for overlapping work" : "Allow overlapping work",
      grid(toggle(sec, at("serializeFileConflicts"), {
        label: "Serialize file conflicts",
        preset: false,
        help: "Hold issues whose touched files overlap an open running ticket, and avoid launching conflicting ready issues at once.",
      })),
    ),
    fold(
      "Repositories",
      repos,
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
          help: "One owner/name per line. Exclusions take priority over discovery and both lists above.",
        }),
      ),
    ),
    fold(
      "Label & milestone filters",
      filter || "All open issues",
      meta("Leave both blank for all open issues. Filtered issues stay on the dependency graph."),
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
      n(["link", "down"], {
        label: "Nudge after",
        unit: "minutes",
        min: 1,
        help: "Remind an idle thread.",
        more: {
          label: "Can I pause nudges?",
          keywords: "stop mute disable turn off",
          text: "To pause reminders and escalations for one thread, open More on its card and choose a snooze time. The board requires a nudge interval of at least one minute.",
        },
      }),
      n(["link", "miss"], { label: "Escalate after", unit: "nudges", min: 1, help: "Count only unanswered nudges." }),
      n(["link", "stall"], { label: "Report a stall after", unit: "minutes", min: 1, help: "Alert the parent if a busy thread goes silent. Must exceed the nudge interval." }),
    ),
    fold(
      "Message limits",
      "Wake, reply and digest length",
      grid(
        n(["bodyCap"], { label: "Wake body cap", unit: "characters", min: 0, help: "Characters of a wake sent inline." }),
        n(["replyCap"], { label: "Reply body cap", unit: "characters", min: 0, help: "Characters of a reply sent inline." }),
        n(["digestLines"], { label: "Digest", unit: "lines", min: 0, help: "Lines of notes to include in the next wake." }),
      ),
    ),
    fold(
      "Wake events",
      `${count(m.shown(["wake"]))} of ${CONF_WAKE.length} selected`,
      checks(sec, ["wake"], { label: "Kinds that wake the receiver", options: CONF_WAKE, help: "Other kinds are stored as notes." }),
    ),
    fold(
      "Message roles",
      isObj(m.draft?.roles) && Object.keys(m.draft.roles).length ? "Custom JSON" : "Defaults · Edit JSON",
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

function runtime(m: ConfModel): Item[] {
  const sec = "runtime";
  const n = (key: string, o: NumberOpts) => num(sec, [key], o);
  return [
    grid(
      toggle(sec, ["updateCheck"], { label: "Check for updates" }),
      toggle(sec, ["updatePush"], {
        label: "Listen for new releases",
        help: "Keep one connection to the Inspan release relay. Turn this off for hourly GitHub checks. Both require Check for updates.",
      }),
      toggle(sec, ["autoUpdate"], {
        label: "Install new releases automatically",
        help: "Only Inspan and its paired local worker update here. Inspan waits until no tool calls are running, then installs the release and restarts by itself. Requires Check for updates, and gh signed in, or the GitHub App, to check where each release was built. Without it, or in a build from a checkout or a service your system doesn't manage, the board only shows the offer.",
      }),
      n("watcherIntervalSecs", { label: "Watcher interval", unit: "seconds", min: 0, help: "Less than 5 runs as 5." }),
    ),
    fold(
      "Hold times",
      together(amount(m.shown(["maxHoldMinutes"]), "min for wakes"), amount(m.shown(["limitHoldMinutes"]), "min at limit")),
      grid(
        n("maxHoldMinutes", { label: "Longest wake hold", unit: "minutes", min: 0, step: "any", help: "How long a wake to a busy thread waits." }),
        n("limitHoldMinutes", { label: "Usage limit hold", unit: "minutes", min: 1, max: 10080, help: "From 1 to 10080, which is a week." }),
      ),
    ),
    fold(
      "Script limits",
      together(amount(m.shown(["maxConcurrentRuns"]), "run at once", "runs at once"), amount(m.shown(["cpuBudgetMs"]), "ms CPU")),
      grid(
        n("cpuBudgetMs", { label: "CPU per run", unit: "ms", min: 0, help: "JavaScript CPU time. Waits don't count." }),
        n("defaultTimeoutMs", { label: "Default timeout", unit: "ms", min: 0, help: "Runs as at least 100 and at most the longest timeout." }),
        n("maxTimeoutMs", { label: "Longest timeout", unit: "ms", min: 100, help: "100 or more." }),
        n("maxConcurrentRuns", { label: "Runs at once", unit: "runs", min: 1, restart: true, help: "Each can use 64 MB. On Linux, raise the unit's memory limits with it." }),
        n("runQueueMs", { label: "Wait for a free run", unit: "ms", min: 0 }),
      ),
    ),
  ];
}

function upstreams(m: ConfModel): Item[] {
  const sec = "upstreams";
  return [
    grid(lines(sec, ["deny"], { label: "Denied T3 tools", help: "Scripts can’t call these tools after you save. Enter one per line." })),
    fold(
      "MCP servers",
      together(amount(count(m.shown(["upstreams"])), "upstream", "upstreams"), "JSON · Needs restart"),
      jsonField(sec, ["upstreams"], {
        label: "Upstreams (JSON)",
        restart: true,
        empty: [],
        help: "A list of MCP servers. A stdio server runs a command on the host. Reference secrets with ${env:NAME} or ${file:path}.",
      }, {
        label: "Example servers (disabled)",
        value: (): Json => [
          { name: "docs", enabled: false, transport: "http", http: { url: "https://example.com/mcp", headers: { Authorization: "Bearer ${env:DOCS_TOKEN}" } } },
          { name: "local_docs", enabled: false, transport: "stdio", stdio: { command: "my-mcp-server" } },
        ],
      }),
    ),
  ];
}

export const TYPESAFE_REGIONS = [
  ["https://api.typesafe.ai", "Any region"],
  ["https://api.us.typesafe.ai", "United States only (1.1×)"],
] as const;

export const DECISION_PROVIDERS = [
  ["off", "Off"],
  ["typesafe", "Hosted (TypeSafe Jev)"],
  ["unridden", "Local (Sidepull)"],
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
  const provider = getAt(m.draft ?? undefined, ["decisions", "provider"]);
  const selected = provider ?? (hosted ? "typesafe" : "off");
  const features = [["activity", "Activity"], ["replies", "Replies"], ["ask", "Ask"], ["launch", "Launch"], ["glance", "Glance"]] as const;
  const enabled = features.filter(([key]) => m.shown([sec, key]) === true).map(([, name]) => name);
  const available = selected === "unridden" || (selected === "typesafe" && hosted);
  const summary = enabled.length
    ? together(enabled.join(", "), available ? "" : "Inactive")
    : "Activity, replies, Ask, Launch and Glance · All off";
  const hint: Item = selected === "unridden"
    ? { t: "meta", part: "local", text: "Local uses a model on the Inspan host. If unavailable, the board uses its own rules." }
    : selected === "typesafe"
      ? {
          t: "meta",
          text: hosted ? "Hosted requires a TypeSafe API key." : "TypeSafe is off. Enable it and set an API key to use Hosted.",
          link: { label: "TypeSafe settings", field: "typesafe.enabled" },
        }
      : meta(provider === "off"
          ? "The board uses its own rules. These features stay inactive until you choose a provider."
          : "TypeSafe is off, so the board uses its own rules. Enabling it activates the features selected below.");
  const featuresPanel = fold(
    "What the model can do",
    summary,
    grid(
      toggle(sec, ["decisions", "activity"], {
        label: "Label current activity",
        preset: false,
        help: "Label progress and infer why work is waiting. Hosted can charge for past notes on closed tickets, model changes and repeat checks.",
        more: {
          label: "What gets sent and billed",
          text: "Activity and Issues in progress use these labels. For an unexplained wait, only the words of the open wait are sent. Glance marks the answer as inferred. Hosted can bill for each eligible note without a saved decision for the selected model version and rubric, and once per open wait after each restart or settings change.",
        },
      }),
      toggle(sec, ["decisions", "glance"], {
        label: "Judge titles and asks for Glance",
        preset: false,
        help: "Pick a short name for long titles, sort new issues, and say what a card wants from you. Hosted bills each title and ask, and again after a restart or settings change.",
        more: {
          label: "What Glance sends",
          text: "Each request holds one title or one card's short ask, up to 300 characters. Text that redaction would change is not sent. A short name is always words copied from the title. These answers change only what the page shows, never counts, order or status.",
        },
      }),
      toggle(sec, ["decisions", "replies"], {
        label: "Check ambiguous card replies",
        preset: false,
        help: "Distinguish questions, comments and decisions before acting on a reply. Hosted bills each check.",
        more: {
          label: "When the board checks a reply",
          text: "The provider gets the short question, button choices and reply, with redactions. Buttons, Discuss and explicit hold or merge words on ticket cards skip the check. If disabled, slow or unsuccessful, the board uses its own rules after at most about a second.",
        },
      }),
      toggle(sec, ["decisions", "ask"], {
        label: "Answer common Ask questions on the board",
        preset: false,
        help: "Answer questions about tasks, checks and capacity. Only the question goes to the provider. Other requests and unclear answers start a thread.",
      }),
      toggle(sec, ["decisions", "launch"], {
        label: "Suggest Launch projects",
        preset: false,
        help: "Confirm a suggested project for a single issue number. Hosted may bill once per qualifying launch.",
      }),
    ),
  );
  featuresPanel.expanded = available || undefined;
  return [
    slot(sec, [["decisions"]]),
    grid(
      select(sec, ["decisions", "provider"], {
        label: "Provider",
        preset: null,
        options: [[null, `Follow TypeSafe (now ${hosted ? "Hosted" : "Off"})`], ...DECISION_PROVIDERS],
        help: "Hosted sends text to TypeSafe and can bill for saved notes and repeat checks. Local never sends the API key and never falls back to TypeSafe.",
      }),
    ),
    hint,
    featuresPanel,
  ];
}

function typesafe(m: ConfModel): Item[] {
  const sec = "typesafe";
  const at = (key: string) => ["typesafe", key];
  const region = TYPESAFE_REGIONS.find(([url]) => url === m.shown(at("baseUrl")))?.[1];
  const model = m.shown(at("model"));
  const duplicates = count(m.shown(at("reviewDuplicates")));
  return [
    slot(sec, [["typesafe"]]),
    grid(
      toggle(sec, at("enabled"), { label: "Enabled", preset: false, help: "Allow Inspan to send questions to TypeSafe." }),
    ),
    fold(
      "Agent access & review findings",
      m.shown(at("enabled"))
        ? together(m.shown(at("sandbox")) ? "Agents allowed" : "Agents off", duplicates ? amount(duplicates, "repository", "repositories") : "")
        : "Inactive while TypeSafe is off",
      grid(
        toggle(sec, at("sandbox"), { label: "Agent access", preset: false, help: "Allow agents to call typesafe.ask, billed to this key. Requires TypeSafe to be enabled." }),
        lines(sec, at("reviewDuplicates"), { label: "Duplicate review findings", preset: [], placeholder: "owner/repo", help: "List one repository per line to send redacted pairs of review findings for a worker to confirm as duplicates. Leave empty to send nothing. Requires TypeSafe to be enabled." }),
      ),
    ),
    fold(
      "Model and requests",
      together(typeof model === "string" ? model : "", region ?? "", amount(m.shown(at("timeoutSecs")), "s timeout")),
      grid(
        text(sec, at("model"), { label: "Model", placeholder: "jev-1.16.0", help: "Pin a version with an ID like jev-1.16.0, or follow updates with an alias like jev-latest." }),
        select(sec, at("baseUrl"), { label: "Region", options: TYPESAFE_REGIONS, help: "US-only processing costs 1.1 times the normal rate." }),
        num(sec, at("timeoutSecs"), { label: "Timeout", unit: "seconds", min: 1, max: 300, help: "Total time for a call, including retries. Choose 1 to 300 seconds." }),
      ),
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
  const from = v === null ? "the 0% default" : `${v}% from ${m.instanceName(typeof id === "string" ? id : "")}`;
  return { placeholder: String(v ?? 0), note: (overridden ? "Overrides " : "Inherits ") + from + "." };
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
    meta("Keep part of each instance’s usage for direct work. Members inherit this reserve unless you set their own."),
    slot(sec, [["instances"]]),
  ];
  const ids = instanceIds(m);
  const title = "Instance reserves";
  const anchor = "conf-reserves";
  const invalid = all !== undefined && !isObj(all);
  if (invalid || !ids.length) {
    const message = invalid ? "Fix instances under All keys (JSON)." : "Instances appear here when T3 lists them.";
    return { ...fold(title, invalid ? "Check configuration" : "No instances yet", head, meta(message)), anchor };
  }
  const hint = sharedNamesHint(m);
  const reserves = ids.map((id) => {
    const entry = getAt(all, [id]);
    if (entry !== undefined && !isObj(entry)) return undefined;
    const n = getAt(entry, ["reserve"]) ?? 0;
    return typeof n === "number" && n >= 0 && n <= 100 ? n : undefined;
  });
  const reserved = reserves.filter((n) => n !== undefined && n > 0).length;
  const summary = reserves.includes(undefined) ? "Check configuration"
    : ids.length <= 2 && !hint ? together(...ids.map((id, i) => `${m.instanceName(id)} ${reserves[i]}%`))
    : reserved ? `${reserved} of ${ids.length} instances with reserves` : "No capacity set aside";
  const panel = fold(
    title,
    summary,
    head,
    hint ? [meta(hint, "shared-names")] : [],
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
  panel.anchor = anchor;
  return panel;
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
      num(sec, at("weight"), { label: "Weight", min: 1, preset: 1, reset: false, help: "Relative share of launches. Minimum 1." }),
      num(sec, at("reserve"), {
        label: "Reserve",
        unit: "%",
        min: 0,
        max: 100,
        step: "any",
        help: "Keep 0 to 100% for direct work.",
        presetText: "Inherited",
        resetText: "Inherit",
        resetLabel: `Clear the reserve of ${who} so it inherits its instance's`,
        inherit: inheritedReserve(m, draftAt(at("instanceId")), draftAt(at("reserve")) !== undefined),
      }),
      num(sec, at("cost"), { label: "Cost", min: 0, step: "any", preset: 1, reset: false, help: "Used by Cheapest. Minimum 0." }),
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
      ["ticket", "Ticket"],
      ["worker", "Worker"],
      ["ask", "Ask"],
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
    grid(
      toggle(sec, [...path, "mixed"], {
        label: "Mixed drivers",
        preset: false,
        reset: false,
        help: "Use a model and effort per member. Turning this off keeps the first member’s choices.",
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
    { t: "poolsHead", hasPools: names.length > 0 },
    ...(names.length ? [] : [meta("No pools yet.")]),
    ...names.map((name) => poolItem(m, name)),
    { t: "newPool" },
    instances(m),
  ];
}

export function buildSection(m: ConfModel, sec: Section): Item[] {
  if (sec === "overview" || sec === "workflow" || sec === "browser" || sec === "themes" || !m.draft) return [];
  switch (sec) {
    case "launches":
      return launches(m);
    case "pools":
      return pools(m);
    case "board":
      return board(m);
    case "access":
      return access(m);
    case "flow":
      return flow(m);
    case "links":
      return links(m);
    case "components":
      return [];
    case "runtime":
      return runtime(m);
    case "upstreams":
      return upstreams(m);
    case "decisions":
      return decisions(m);
    case "typesafe":
      return typesafe(m);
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
      else if (it.t === "fold") walk(it.items, it.head);
      else if (it.t === "named") walk(it.items, it.label);
      else if (it.t === "pool") walk(it.items, it.name);
      else if (it.t === "members") for (const x of it.list) walk(x.items, `${it.name} · Member ${x.index + 1}`);
    }
  };
  walk(items);
  return out;
}

function memberReason(x: LiveMember): string {
  const r = plain(x.reason ?? "");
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
        notes.push(plain(running.error));
        tone = "bad";
      }
      notes.push(...(running.warnings ?? []).map(plain));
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
    plain(x.limitReason ?? ""),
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
