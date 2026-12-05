export interface Tok {
  t: "tok";
  kind: string;
  id: string;
  cut?: string;
}

const REF_TOK = /\[\[([a-z]+):([^[\]\n]+)\]\]/y;
const REF_TOK_CUT = /\[\[([a-z]*)(?::([^[\]\n]*?))?\]?(\.\.\.|…)(?=[*_`~]*$)/y;

export function tokAt(s: string, i: number, tail: boolean): { len: number; n: Tok } | null {
  if (!s.startsWith("[[", i)) return null;
  REF_TOK.lastIndex = i;
  let m = REF_TOK.exec(s);
  const id = m?.[2]?.trim();
  if (m && id) return { len: m[0].length, n: { t: "tok", kind: m[1] ?? "", id } };
  if (!tail) return null;
  REF_TOK_CUT.lastIndex = i;
  m = REF_TOK_CUT.exec(s);
  if (!m) return null;
  return { len: m[0].length, n: { t: "tok", kind: m[1] ?? "", id: (m[2] ?? "").trim(), cut: m[3] ?? "" } };
}

export type TokPart = { t: "text"; s: string } | Tok;

export function tokSplit(s: string, tail: boolean): TokPart[] {
  const out: TokPart[] = [];
  let buf = "";
  for (let i = 0; i < s.length; ) {
    const k = tokAt(s, i, tail);
    if (!k) {
      buf += s[i];
      i += 1;
      continue;
    }
    if (buf) out.push({ t: "text", s: buf });
    buf = "";
    out.push(k.n);
    i += k.len;
  }
  if (buf) out.push({ t: "text", s: buf });
  return out;
}

export function tokId(n: Tok): string {
  return n.id + (n.cut ?? "");
}

export function untok(s: string): string {
  return tokSplit(s, true)
    .map((n) => (n.t === "tok" ? tokId(n) : n.s))
    .join("");
}
