export const VERSION_META = "inspan-version";
const PLACEHOLDER = "{{VERSION}}";

export function readPageVersion(doc: Document = document): string | null {
  const v = doc.querySelector<HTMLMetaElement>(`meta[name="${VERSION_META}"]`)?.content.trim() ?? "";
  return v && v !== PLACEHOLDER ? v : null;
}
