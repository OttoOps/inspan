export const STASH_PREFIX = "inspan:v2:settings:";

export function settingsWaiting(): boolean {
  try {
    const s = window.sessionStorage;
    for (let i = 0; i < s.length; i++) if (s.key(i)?.startsWith(STASH_PREFIX)) return true;
    return false;
  } catch {
    return false;
  }
}
