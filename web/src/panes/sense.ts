import { useMemo } from "react";
import type { AskSense as AskKind } from "../api/generated/AskSense";
import type { BoardSense } from "../api/generated/BoardSense";
import type { ReportSense as ReportKind } from "../api/generated/ReportSense";
import { useBoard } from "../store/react";
import { plain } from "./markdown";

export type { AskKind, ReportKind };
export const REPORT_KINDS: readonly ReportKind[] = ["broken", "experience", "upkeep"];
export const ASK_KINDS: readonly AskKind[] = ["approve", "choose", "provide", "unblock"];

export interface Sense {
  by: string;
  reports: Readonly<Record<string, ReportKind>>;
  asks: Readonly<Record<string, AskKind>>;
  names: Readonly<Record<string, string>>;
}

const pick = <T extends string>(raw: unknown, allowed: readonly T[]): Record<string, T> => {
  const out: Record<string, T> = {};
  if (!raw || typeof raw !== "object") return out;
  for (const [k, v] of Object.entries(raw)) {
    const hit = allowed.find((a) => a === v);
    if (hit) out[k] = hit;
  }
  return out;
};

export function readSense(raw: unknown): Sense | null {
  if (!raw || typeof raw !== "object") return null;
  const s: { readonly [K in keyof BoardSense]?: unknown } = raw;
  const names: Record<string, string> = {};
  if (s.names && typeof s.names === "object")
    for (const [raw, value] of Object.entries(s.names)) {
      const full = plain(raw);
      const short = typeof value === "string" ? plain(value).trim() : "";
      if (short && full.toLowerCase().includes(short.toLowerCase())) names[full] = short;
    }
  return {
    by: s.provider === "typesafe" ? "Jev" : "Sidepull",
    reports: pick(s.reports, REPORT_KINDS),
    asks: pick(s.asks, ASK_KINDS),
    names,
  };
}

export function useSense(): Sense | null {
  const raw = useBoard((s) => s.board?.sense ?? null);
  return useMemo(() => readSense(raw), [raw]);
}
