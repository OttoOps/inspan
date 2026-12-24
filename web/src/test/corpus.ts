import corpus from "../api/fixtures/markdown-corpus.json";

export interface CorpusCase {
  name: string;
  source: string;
  plain: string;
  links: string[];
  refs: string[];
}

export const CORPUS: readonly CorpusCase[] = corpus.cases;

const RAW = /\]\(|\[\[|\]\]|`|\*\*|__|javascript:|vbscript:|data:text|file:\/\/|(?<![\w*])\*\w|\w\*(?![\w*])|(?<![\w/.-])_\w[^_]*\w_(?!\w)/i;
const KEPT = /__init__(?: by \*\*\w*)?/g;
const LOST = /ACTION NEEDED|init by kwargs/;
const LABELS = ["title", "aria-label", "aria-description", "aria-valuetext", "alt", "placeholder"];

export const MARKUP: readonly CorpusCase[] = CORPUS.filter((c) => !RAW.test(c.plain.replace(KEPT, "")));

export const tagged = (c: CorpusCase): string => `Case${CORPUS.indexOf(c)} ${c.source}`;

export function shownCases(root: ParentNode): Set<string> {
  const said = [root.textContent ?? "", ...[...root.querySelectorAll("*")].flatMap((el) => LABELS.map((a) => el.getAttribute(a) ?? ""))].join("\n");
  return new Set(MARKUP.filter((c) => new RegExp(`Case${CORPUS.indexOf(c)}\\b`).test(said)).map((c) => c.name));
}

export function leaks(root: ParentNode): string[] {
  const out: string[] = [];
  const note = (where: string, said: string) => {
    const read = said.replace(KEPT, "");
    const at = (RAW.exec(read) ?? LOST.exec(read))?.index;
    if (at !== undefined) out.push(`${where}: ${read.slice(Math.max(0, at - 60), at + 60)}`);
  };
  for (const el of root.querySelectorAll<HTMLElement>("*")) {
    for (const a of LABELS) if (!(a === "title" && el.getAttribute("href") === el.title)) note(`${el.tagName.toLowerCase()}.${el.className}[${a}]`, el.getAttribute(a) ?? "");
    const inline = [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim());
    if (inline && !el.closest("style, script, textarea, a, strong, em, code")) note(`${el.tagName.toLowerCase()}.${el.className}`, el.textContent ?? "");
    if (el instanceof HTMLAnchorElement && el.hasAttribute("href") && !/^(?:https?:\/\/|#|\/)/.test(el.getAttribute("href") ?? "")) out.push(`a[href]: ${el.getAttribute("href")}`);
  }
  return [...new Set(out)];
}
