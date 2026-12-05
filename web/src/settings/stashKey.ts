export const STASH_PREFIX = "inspan:v2:settings:";

export const SECRET = /token|secret|passw|credential|api[-_]?key|private[-_]?key|auth|cookie|bearer|session/i;

const TOKEN = /\b(?:gh[pousr]_|github_pat_|glpat-|sk-|xox[abprs]-|AKIA|AIza|eyJ)[\w-]{6,}|[\w+=-]{40,}/;

export function tokenText(text: string): boolean {
  return TOKEN.test(text);
}

export function secretText(text: string): boolean {
  return SECRET.test(text) || TOKEN.test(text);
}

export function settingsWaiting(): boolean {
  try {
    const s = window.sessionStorage;
    for (let i = 0; i < s.length; i++) if (s.key(i)?.startsWith(STASH_PREFIX)) return true;
    return false;
  } catch {
    return false;
  }
}
