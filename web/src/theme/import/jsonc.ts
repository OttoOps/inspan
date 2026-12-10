export type Parsed = { ok: true; value: unknown } | { ok: false; message: string };

function blankComments(text: string): string | null {
  let out = "";
  let i = 0;
  while (i < text.length) {
    const ch = text[i]!;
    if (ch === '"') {
      const start = i;
      i++;
      while (i < text.length && text[i] !== '"') i += text[i] === "\\" ? 2 : 1;
      i++;
      out += text.slice(start, i);
      continue;
    }
    if (ch === "/" && text[i + 1] === "/") {
      while (i < text.length && text[i] !== "\n" && text[i] !== "\r") {
        out += " ";
        i++;
      }
      continue;
    }
    if (ch === "/" && text[i + 1] === "*") {
      const end = text.indexOf("*/", i + 2);
      if (end < 0) return null;
      out += text.slice(i, end + 2).replace(/[^\r\n]/g, " ");
      i = end + 2;
      continue;
    }
    out += ch;
    i++;
  }
  return out;
}

function dropTrailingCommas(text: string): string {
  let out = "";
  let last = "";
  let i = 0;
  while (i < text.length) {
    const ch = text[i]!;
    if (ch === '"') {
      const start = i;
      i++;
      while (i < text.length && text[i] !== '"') i += text[i] === "\\" ? 2 : 1;
      i++;
      out += text.slice(start, i);
      last = '"';
      continue;
    }
    if (ch === "," && last !== "{" && last !== "[" && last !== ",") {
      let j = i + 1;
      while (j < text.length && /\s/.test(text[j]!)) j++;
      if (text[j] === "}" || text[j] === "]") {
        out += " ";
        i++;
        continue;
      }
    }
    if (!/\s/.test(ch)) last = ch;
    out += ch;
    i++;
  }
  return out;
}

export function parseJsonc(text: string): Parsed {
  const bare = blankComments(text);
  if (bare === null) return { ok: false, message: "has a /* comment that never closes" };
  try {
    return { ok: true, value: JSON.parse(dropTrailingCommas(bare)) };
  } catch (err) {
    return { ok: false, message: `is not valid JSON: ${err instanceof Error ? err.message : String(err)}` };
  }
}
