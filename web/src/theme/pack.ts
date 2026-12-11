import type { ThemeFile, ThemePack } from "./schema";

export const packOf = (file: unknown): ThemePack | null => {
  const pack = (file as ThemeFile | null)?.source?.pack;
  return pack && typeof pack.extension === "string" && typeof pack.version === "string" && typeof pack.palette === "string" ? pack : null;
};

export function sameRelease(a: ThemePack, b: ThemePack): boolean {
  return a.extension.toLowerCase() === b.extension.toLowerCase() && a.version === b.version;
}

export function samePack(a: ThemePack, b: ThemePack): boolean {
  return sameRelease(a, b) && a.palette === b.palette;
}

export function releaseKey(pack: ThemePack): string {
  return `pack:${pack.extension.toLowerCase()}@${pack.version}`;
}

export function splitExtension(extension: string): { namespace: string; name: string } | null {
  const at = extension.indexOf(".");
  return at > 0 && at < extension.length - 1 ? { namespace: extension.slice(0, at), name: extension.slice(at + 1) } : null;
}
