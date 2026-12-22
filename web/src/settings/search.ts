import { BUILTIN_THEMES } from "../theme/builtins";
import { entryKey } from "../theme/picker";
import { CONF_SECTIONS, sectionLabel, type Section } from "./conf";
import type { SectionField } from "./sections";

export interface Destination {
  sec: Section;
  label: string;
  group?: string;
  field?: string;
  selector?: string;
  keywords?: string;
}

export const PANEL_TITLES: Record<Section, string> = {
  overview: "Overview",
  launches: "Launch models",
  pools: "Model pools",
  decisions: "Board decisions",
  typesafe: "TypeSafe (Jev)",
  board: "Board defaults",
  browser: "This browser",
  themes: "Themes",
  access: "Remote access",
  flow: "Flow queue",
  workflow: "Worker workflow",
  links: "Messages & nudges",
  components: "Components & updates",
  runtime: "Runtime",
  upstreams: "Tools & upstreams",
  json: "All keys (JSON)",
};

export const SHORTCUTS = {
  pool: { sec: "pools", label: "New pool", keywords: "add create name", selector: "#conf-pool-name" },
  ticket: { sec: "launches", label: "Ticket launches", keywords: "model models.ticket instance provider effort pool", selector: '[data-picker="ticket"] [aria-pressed="true"]' },
  worker: { sec: "launches", label: "Worker launches", keywords: "model models.worker PR instance provider effort pool", selector: '[data-picker="worker"] [aria-pressed="true"]' },
  ask: { sec: "launches", label: "Ask box", keywords: "model board.askModel board.askPool board.askInstanceId board.askEffort provider", selector: '[data-picker="ask"] [aria-pressed="true"]' },
  appearance: { sec: "browser", label: "Appearance", keywords: "dark light system mode color theme", selector: "#pref-appearance input:checked" },
  density: { sec: "browser", label: "Compact rows", keywords: "density comfortable spacing", selector: "#pref-density" },
  layout: { sec: "browser", label: "Layout", keywords: "personal workspace dispatch layout default this browser density glance preset", selector: "#pref-layout" },
} satisfies Record<string, Destination>;

const CUSTOM: Destination[] = [
  ...Object.values(SHORTCUTS),
  { sec: "browser", label: "Glance layout", keywords: "personal workspace dispatch preset", selector: "#pref-layout" },
  { sec: "pools", label: "Instance reserves", keywords: "usage limit quota", selector: "#conf-reserves" },
  { sec: "typesafe", label: "API key", keywords: "typesafe.apiKey test replace remove hosted Jev", selector: ".ts-key h3" },
  { sec: "workflow", label: "Review", keywords: "reviewer skill pull request PR repo overrides", selector: "#wf-review" },
  { sec: "workflow", label: "Reviewer model", keywords: "models.reviewer effort fallback pool list", selector: "#wf-reviewer-h, #wf-reviewer-repo-h" },
  { sec: "workflow", label: "Review arguments", keywords: "review.args rounds focus review-loop", selector: "#wf-reviewArgs-h, #wf-reviewArgs-repo-h" },
  { sec: "workflow", label: "Passes", keywords: "skills worker before publishing repo overrides", selector: "#wf-passes-h" },
  { sec: "workflow", label: "Credential renewal", keywords: "credentials patterns authentication regex", selector: "#wf-credentials-h" },
  { sec: "workflow", label: "Delivery", keywords: "merge tag deploy steps", selector: "#wf-delivery-h" },
  { sec: "workflow", label: "Tiers", keywords: "model fallback senior mid fast", selector: "#wf-tiers-h" },
  { sec: "workflow", label: "Roles", keywords: "repository bindings project developer reviewer", selector: "#wf-roles-h" },
];

const ALIASES: Record<string, string> = {
  "board.runtimeMode": "permissions approval access",
  "board.remote.mode": "remote access pairing tailscale permissions devices",
  "board.remote.settingsUsers": "admin permissions allow owner",
  "link.down": "workflow links idle nudge interval nudges",
  "link.miss": "workflow links escalate",
  "link.stall": "workflow links stall",
  "board.undoSecs": "delay dismiss reply",
  "maxActiveWork": "concurrency concurrent workers parallelism capacity",
  "maxTicketsTotal": "concurrent tickets capacity limit",
  "flow.maxTickets": "max open tickets queue concurrency automatic launches",
  "flow.idleReleaseMinutes": "inactive stalled waiting tickets free slots timeout",
  "flow.serializeFileConflicts": "overlapping files",
  "decisions.provider": "AI local model install download Sidepull Unridden hosted TypeSafe Jev",
  "decisions.glance": "short names titles new issues asks page Jev Unridden Sidepull local hosted",
  "upstreams": "MCP servers tools integrations",
  "deny": "MCP block tools permissions deny list",
  "": "config.json raw configuration file harness",
};

const THEME_LINKS = [
  ["Apply to", ".tl-apply input:checked", "theme both light dark modes scope everyone"],
  ["Your themes", ".tl-saved > summary", "saved custom colors palettes packs edit export delete"],
  ["Built-in themes", ".tl-presets > summary", "customize colors palettes"],
  ["Import a theme", ".tl-import summary", "add install palette"],
  ["Open VSX", ".ti-search", "import a theme extension VS Code"],
  ["From a file", ".ti-file-head", "import file theme json base16 base24"],
  ["Paste a theme", ".ti-paste", "import json"],
] as const;

export interface SearchFeatures {
  overrides: boolean;
  themes: boolean;
  themeChat: boolean;
}

export function destinations(fields: readonly SectionField[], features: SearchFeatures): Destination[] {
  const entries: Destination[] = CONF_SECTIONS.map(([sec, label]) => ({ sec, label: PANEL_TITLES[sec], keywords: sec === "components" ? "versions upgrades dependencies Sidepull Drawbar Git Cargo worker release" : label }));
  entries.push(...CUSTOM);
  if (features.themes) {
    for (const [label, selector, keywords] of THEME_LINKS) {
      entries.push({ sec: "themes", label, keywords, selector });
    }
    for (const { id, name } of [{ id: null, name: "Default" }, ...BUILTIN_THEMES]) {
      entries.push({ sec: "themes", label: name, group: "Built-in themes", selector: `[data-theme-key="${entryKey(id)}"] summary` });
    }
  }
  if (features.themeChat) entries.push({ sec: "themes", label: "Theme chat", keywords: "AI describe customize", selector: ".tp-ai-input" });
  if (features.overrides) entries.push({ sec: "launches", label: "Repository and project overrides", keywords: "repo models ticket worker", selector: ".md-targets > summary" });
  for (const { sec, spec, key, group } of fields) {
    if (!spec) continue;
    const options = spec.kind === "select" ? spec.options.flat() : spec.kind === "checks" ? spec.options : [];
    const keywords = [ALIASES[key], spec.unit, spec.help, ...options].join(" ");
    entries.push({ sec, label: spec.label, group, field: key, keywords });
    if (spec.more) {
      const help = [key, spec.label, keywords, spec.more.keywords, spec.more.text].join(" ");
      entries.push({ sec, label: spec.more.label, group, keywords: help, selector: `[data-help-for="${key}"]` });
    }
  }
  return entries;
}

function words(text: string): string {
  return text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
}

export function searchSettings(entries: readonly Destination[], input: string): Destination[] {
  const query = words(input);
  if (!query) return [];
  const parts = query.split(" ");
  return entries
    .map((d) => {
      const name = words(d.label);
      const key = words(d.field ?? "");
      const title = words([d.group, d.label, d.field, sectionLabel(d.sec)].join(" "));
      const text = title + " " + words(d.keywords ?? "");
      const rank = name === query || key === query ? 0
        : name.startsWith(query) ? 1
        : name.includes(query) || key.includes(query) ? 2
        : parts.every((part) => title.includes(part)) ? 3
        : parts.every((part) => text.includes(part)) ? 4
        : -1;
      return { d, rank };
    })
    .filter(({ rank }) => rank >= 0)
    .sort((a, b) => a.rank - b.rank)
    .map(({ d }) => d);
}
