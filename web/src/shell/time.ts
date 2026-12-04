const OPTS: Intl.DateTimeFormatOptions = {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
  timeZoneName: "short",
  calendar: "gregory",
  numberingSystem: "latn",
};

interface Zoned {
  year: string;
  month: string;
  day: string;
  hour: string;
  minute: string;
  timeZoneName: string;
}

let format: Intl.DateTimeFormat | null = null;

function zoned(at: number): Zoned | null {
  if (!Number.isFinite(at) || at <= 0) return null;
  const out: Zoned = { year: "", month: "", day: "", hour: "", minute: "", timeZoneName: "" };
  try {
    format ??= new Intl.DateTimeFormat(undefined, OPTS);
    for (const p of format.formatToParts(new Date(at))) if (p.type in out) out[p.type as keyof Zoned] = p.value;
  } catch {
    return null;
  }
  if (out.hour === "24") out.hour = "00";
  return out;
}

export function clock(local: string | null | undefined): string {
  const m = /^(.*\d)\s+([A-Za-z][A-Za-z0-9]{1,5}|[+-]\d{2,4})$/.exec(local ?? "");
  return m?.[1] ?? local ?? "";
}

export function stamp(iso: string | null | undefined): string | null {
  const z = zoned(Date.parse(iso ?? ""));
  return z ? `${z.year}-${z.month}-${z.day} ${z.hour}:${z.minute}${z.timeZoneName ? ` ${z.timeZoneName}` : ""}` : null;
}

export function hm(iso: string | null | undefined, local?: string | null): string {
  const z = zoned(Date.parse(iso ?? ""));
  return z ? `${z.hour}:${z.minute}` : local ? clock(local) : "";
}

export function ymdhm(iso: string | null | undefined, local?: string | null): string {
  const z = zoned(Date.parse(iso ?? ""));
  return z ? `${z.year}-${z.month}-${z.day} ${z.hour}:${z.minute}` : local ? clock(local) : "";
}

export function hmAt(at: number): string {
  const z = zoned(at);
  return z ? `${z.hour}:${z.minute}` : "";
}

export function viewerZone(now: number): string {
  return zoned(now)?.timeZoneName ?? "";
}
