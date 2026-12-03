export const CSRF_HEADER = "X-Inspan-CSRF";
export const CSRF_META = "inspan-csrf";
const PLACEHOLDER = "{{CSRF}}";

export function readCsrfToken(doc: Document = document): string {
  const meta = doc.querySelector<HTMLMetaElement>(`meta[name="${CSRF_META}"]`);
  const token = meta?.content.trim() ?? "";
  return token === PLACEHOLDER ? "" : token;
}

export function isLoopbackHost(hostname: string): boolean {
  const host = hostname.toLowerCase();
  return host === "localhost" || host === "[::1]" || host === "::1" || /^127(\.\d{1,3}){3}$/.test(host);
}
