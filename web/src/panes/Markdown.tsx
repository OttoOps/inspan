import { Fragment, useContext, useRef, type MouseEvent, type ReactNode } from "react";
import { CopyButton } from "../shell/popover";
import { useOptionalBoardStore } from "../store/react";
import { mdPlain, type Block, type Line, type ListBlock } from "./markdown";
import { safeUrl } from "./needs";
import { RefTab, RefTok } from "./RefChip";
import "./markdown.css";

function MdLink({ href, children }: { href: string; children: ReactNode }) {
  const store = useOptionalBoardStore();
  const tab = useContext(RefTab);
  const click = (e: MouseEvent<HTMLAnchorElement>) => {
    if (!store || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    if (store.openThread(href)) e.preventDefault();
  };
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" title={href} tabIndex={tab} onClick={click}>
      {children}
    </a>
  );
}

export function Inlines({ line }: { line: Line }) {
  return (
    <>
      {line.map((n, i) => {
        if (n.t === "text") return <Fragment key={i}>{n.s}</Fragment>;
        if (n.t === "code") return <code key={i}>{n.s}</code>;
        if (n.t === "tok") return <RefTok key={i} tok={n} />;
        if (n.t === "b")
          return (
            <strong key={i}>
              <Inlines line={n.kids} />
            </strong>
          );
        if (n.t === "i")
          return (
            <em key={i}>
              <Inlines line={n.kids} />
            </em>
          );
        const u = safeUrl(n.href);
        if (!u) return <Inlines key={i} line={n.kids} />;
        return (
          <MdLink key={i} href={u}>
            {n.bare || !n.kids.length ? u : <Inlines line={n.kids} />}
          </MdLink>
        );
      })}
    </>
  );
}

export function Lines({ lines }: { lines: Line[] }) {
  return (
    <>
      {lines.map((l, i) => (
        <Fragment key={i}>
          {i ? <br /> : null}
          <Inlines line={l} />
        </Fragment>
      ))}
    </>
  );
}

const TASK = /^\s*(\[[ xX]\]|[✓✔✗✘☐])\s+/;
const TICK = { done: ["✓", "Done: "], todo: ["☐", "To do: "], no: ["✗", "Not done: "] } as const;

function taskOf(it: Line[]): { k: keyof typeof TICK; lines: Line[] } | null {
  const first = it[0] ?? [];
  const f = first[0];
  const m = f?.t === "text" ? TASK.exec(f.s) : null;
  if (!m || f?.t !== "text") return null;
  const k = /[xX✓✔]/.test(m[1] ?? "") ? "done" : /[✗✘]/.test(m[1] ?? "") ? "no" : "todo";
  const rest = f.s.slice(m[0].length);
  return { k, lines: [[...(rest ? [{ t: "text" as const, s: rest }] : []), ...first.slice(1)], ...it.slice(1)] };
}

function kvOf(it: Line[]): { key: string; lines: Line[] } | null {
  const l = it[0] ?? [];
  const b = l[0];
  if (b?.t !== "b") return null;
  const key = mdPlain(b.kids).trim();
  const r = l[1];
  const trim = (lines: Line[]) => {
    const first = [...(lines[0] ?? [])];
    const f = first[0];
    if (f?.t === "text") first[0] = { t: "text", s: f.s.replace(/^\s+/, "") };
    return [first, ...lines.slice(1)].filter((x, k) => k === 0 || x.length);
  };
  if (key.length > 1 && key.endsWith(":")) return { key: key.slice(0, -1).trim(), lines: trim([l.slice(1), ...it.slice(1)]) };
  if (r?.t === "text" && /^\s*:/.test(r.s)) return { key, lines: trim([[{ t: "text", s: r.s.replace(/^\s*:\s*/, "") }, ...l.slice(2)], ...it.slice(1)]) };
  return null;
}

interface Item {
  lines: Line[];
  subs: ListBlock[];
}
type Node = { kind: "list"; t: "ul" | "ol"; start: number; items: Item[] } | { kind: "block"; b: Block };

function nest(blocks: Block[]): Node[] {
  const out: Node[] = [];
  let list: Extract<Node, { kind: "list" }> | null = null;
  for (const b of blocks) {
    if (b.t === "ul" || b.t === "ol") {
      const items = b.items.map((lines) => ({ lines, subs: [] as ListBlock[] }));
      const last = list?.items[list.items.length - 1];
      if (b.depth && last) {
        last.subs.push(b);
        continue;
      }
      if (b.cont && list && list.t === b.t) {
        list.items.push(...items);
        continue;
      }
      out.push((list = { kind: "list", t: b.t, start: b.start, items }));
      continue;
    }
    list = null;
    out.push({ kind: "block", b });
  }
  return out;
}

function Sub({ list, kv }: { list: ListBlock; kv: boolean }) {
  return <List t={list.t} start={list.start} items={list.items.map((lines) => ({ lines, subs: [] }))} kv={kv} sub />;
}

function List({ t, start, items, kv, sub }: { t: "ul" | "ol"; start: number; items: Item[]; kv: boolean; sub?: boolean }) {
  const subs = (it: Item) => it.subs.map((s, i) => <Sub key={i} list={s} kv={kv} />);
  const kvs = kv ? items.map((it) => kvOf(it.lines)) : [];
  if (kvs.length && kvs.every((x) => x !== null)) {
    return (
      <dl className="md-kv">
        {kvs.map((x, i) => (
          <Fragment key={i}>
            <dt>{x.key}</dt>
            <dd>
              <Lines lines={x.lines} />
              {subs(items[i] as Item)}
            </dd>
          </Fragment>
        ))}
      </dl>
    );
  }
  const lis = items.map((it, i) => {
    const task = taskOf(it.lines);
    if (!task)
      return (
        <li key={i}>
          <Lines lines={it.lines} />
          {subs(it)}
        </li>
      );
    const [glyph, said] = TICK[task.k];
    return (
      <li key={i} className={`md-task t-${task.k}`}>
        <span className="md-tick" aria-hidden="true">
          {glyph}
        </span>
        <span className="sr">{said}</span>
        <span>
          <Lines lines={task.lines} />
          {subs(it)}
        </span>
      </li>
    );
  });
  const cls = sub ? "md-sub" : undefined;
  return t === "ol" ? (
    <ol className={cls} start={start !== 1 ? start : undefined}>
      {lis}
    </ol>
  ) : (
    <ul className={cls}>{lis}</ul>
  );
}

const isNum = (t: string) => /\d/.test(t) && /^[\s\d.,:%+\-–/]*$/.test(t);

function Table({ b }: { b: Extract<Block, { t: "table" }> }) {
  const num = b.head.map(
    (_, i) =>
      b.rows.length > 0 &&
      b.rows.every((r) => {
        const t = mdPlain(r[i] ?? []).trim();
        return !t || t === "-" || isNum(t);
      }),
  );
  const cls = (i: number) => (b.align[i] ? `a-${b.align[i]}` : num[i] ? "a-right num" : undefined);
  return (
    <div className="md-tw">
      <table className="md-table">
        <thead>
          <tr>
            {b.head.map((c, i) => (
              <th key={i} scope="col" className={cls(i)}>
                <Inlines line={c} />
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {b.rows.map((r, k) => (
            <tr key={k}>
              {b.head.map((_, i) => (
                <td key={i} className={cls(i)}>
                  <Inlines line={r[i] ?? []} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function CodeBlock({ b, copy }: { b: Extract<Block, { t: "code" }>; copy: boolean }) {
  const source = useRef<HTMLElement>(null);
  const text = b.lines.join("\n");
  return (
    <figure className="md-code">
      {b.lang || (copy && text) ? (
        <figcaption>
          {b.lang}
          {copy && text ? <CopyButton label="Copy code" name={b.lang ? `Copy code (${b.lang})` : "Copy code"} text={text} source={source} /> : null}
        </figcaption>
      ) : null}
      <pre tabIndex={0}>
        <code ref={source}>{text}</code>
      </pre>
    </figure>
  );
}

export function Markdown({ blocks, kv = false, className, copyCode = false }: { blocks: Block[]; kv?: boolean; className?: string; copyCode?: boolean }) {
  const nodes: ReactNode[] = nest(blocks).map((n, i) => {
    if (n.kind === "list") return <List key={i} t={n.t} start={n.start} items={n.items} kv={kv} />;
    const b = n.b;
    if (b.t === "h")
      return (
        <h4 key={i} className="md-h">
          <Lines lines={b.lines} />
        </h4>
      );
    if (b.t === "table") return <Table key={i} b={b} />;
    if (b.t === "code") return <CodeBlock key={i} b={b} copy={copyCode} />;
    if (b.t === "quote")
      return (
        <blockquote key={i} className="md-quote">
          <Markdown blocks={b.blocks} kv={kv} copyCode={copyCode} />
        </blockquote>
      );
    if (b.t === "p")
      return (
        <p key={i}>
          <Lines lines={b.lines} />
        </p>
      );
    return null;
  });
  return <div className={className ?? "md"}>{nodes}</div>;
}
