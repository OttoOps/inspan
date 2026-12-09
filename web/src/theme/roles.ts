export const ROLE_GROUPS = {
  ground: ["canvas", "strip", "surface", "surface-raised", "surface-hover", "surface-receded", "code", "code-text"],
  commandBar: ["header", "header-border", "header-text", "header-muted", "header-hover"],
  lines: ["border", "border-strong", "rule", "track"],
  ink: ["text", "text-2", "text-3"],
  primaryAction: ["go", "go-hover", "go-ink"],
  chartSeries: ["series-1", "series-2", "series-3", "series-4"],
  effects: ["shadow-pop", "flash"],
  brand: ["brand"],
} as const;

export const FAMILIES = ["interrupt", "done", "active", "blocker", "paused"] as const;
export type Family = (typeof FAMILIES)[number];

export const FAMILY_PARTS = ["fill", "ink", "text", "surface", "border"] as const;
export type FamilyPart = (typeof FAMILY_PARTS)[number];

export const BLOCKER_MARK = "blocker-mark";

type GroupRole = (typeof ROLE_GROUPS)[keyof typeof ROLE_GROUPS][number];
export type FamilyRole = `${Family}-${FamilyPart}`;
export type Role = GroupRole | FamilyRole | typeof BLOCKER_MARK;

export const FAMILY_ROLES: readonly FamilyRole[] = FAMILIES.flatMap((f) => FAMILY_PARTS.map((p) => `${f}-${p}` as const));

export const ROLES: readonly Role[] = [
  ...Object.values(ROLE_GROUPS).flat(),
  ...FAMILY_ROLES,
  BLOCKER_MARK,
];

export const DERIVED = ["header-veil", "header-focus", "header-interrupt"] as const;
export type Derived = (typeof DERIVED)[number];

export type Palette = Record<Role, string>;
export type ResolvedPalette = Palette & Record<Derived, string>;

const ROLE_SET: ReadonlySet<string> = new Set(ROLES);
export function isRole(name: string): name is Role {
  return ROLE_SET.has(name);
}

export function cssVar(name: Role | Derived): string {
  return `--theme-${name}`;
}

export interface HueBand {
  from: number;
  to: number;
}

export const CHROMA_FLOOR = 0.06;

export const HUE_BANDS: Record<Family, HueBand> = {
  interrupt: { from: 58, to: 95 },
  done: { from: 130, to: 175 },
  active: { from: 225, to: 270 },
  blocker: { from: 350, to: 38 },
  paused: { from: 280, to: 330 },
};

export const BAND_NAMES: Record<Family, string> = {
  interrupt: "warm amber",
  done: "green",
  active: "blue",
  blocker: "red",
  paused: "purple",
};

export function inBand(hue: number, band: HueBand): boolean {
  return band.from <= band.to ? hue >= band.from && hue <= band.to : hue >= band.from || hue <= band.to;
}

export const SATURATED_PARTS: readonly FamilyPart[] = ["fill", "text"];

export const INTERRUPT_BAND_HOLDERS: ReadonlySet<Role | Derived> = new Set<Role | Derived>([
  ...FAMILY_PARTS.map((p) => `interrupt-${p}` as const),
  "go",
  "go-hover",
  "go-ink",
  "header-interrupt",
]);

export function familyOf(role: Role | Derived): Family | null {
  if (role === BLOCKER_MARK) return "blocker";
  if (role === "header-interrupt") return "interrupt";
  for (const f of FAMILIES) if (role.startsWith(`${f}-`)) return f;
  return null;
}
