import { createContext, useContext, type MouseEvent, type ReactNode } from "react";
import { changeNum, changeRef, forgeLabel, forgeTag, onForge } from "../forge";
import { prChip } from "../panes/issues";
import { Mark } from "../panes/Mark";
import { plain, safeUrl } from "../panes/needs";
import { livePr } from "../panes/prs";
import type { TreePr } from "../panes/tickets";
import { useBoardStore } from "../store/react";
import { rcCount, requestedChanges, splitTone, type Ids, type Rc, type RcItem } from "./model";

export const GoneContext = createContext(false);

export const RefuseContext = createContext<(() => void) | null>(null);

type BtnProps = {
  className?: string;
  label?: string;
  title?: string;
  busy?: boolean;
  expanded?: boolean;
  controls?: string;
  pressed?: boolean;
  onClick: () => void;
  children: ReactNode;
};

export function Btn({ className, label, title, busy, expanded, controls, pressed, onClick, children }: BtnProps) {
  const gone = useContext(GoneContext);
  const refuse = useContext(RefuseContext);
  const off = gone || !!busy;
  return (
    <button
      type="button"
      className={className ?? "insp-btn"}
      aria-label={label}
      title={title}
      aria-disabled={off || undefined}
      aria-expanded={expanded}
      aria-controls={controls}
      aria-pressed={pressed}
      onClick={() => {
        if (!off) onClick();
        else if (gone) refuse?.();
      }}
    >
      {children}
    </button>
  );
}

export function ExtLink({ href, label, className, title, children }: { href: string; label?: string; className?: string; title?: string; children: ReactNode }) {
  const refuse = useContext(RefuseContext);
  if (refuse) {
    return (
      <a
        className={className}
        role="link"
        tabIndex={0}
        aria-label={label}
        title={title}
        aria-disabled
        onClick={refuse}
        onKeyDown={(e) => {
          if (e.key !== "Enter") return;
          e.preventDefault();
          refuse();
        }}
      >
        {children}
      </a>
    );
  }
  return (
    <a className={className} href={href} target="_blank" rel="noopener noreferrer" aria-label={label} title={title}>
      {children}
    </a>
  );
}

export function T3Link({ href, label, className, children }: { href: string; label: string; className?: string; children: ReactNode }) {
  const store = useBoardStore();
  const click = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    if (store.openThread(href)) e.preventDefault();
  };
  return (
    <a className={className} href={href} target="_blank" rel="noopener noreferrer" aria-label={label} onClick={click}>
      {children}
    </a>
  );
}

const PATH = {
  chevron: "M6 3.5 10.5 8 6 12.5",
  external: "M9.5 2.5h4v4M13.5 2.5 7.5 8.5M12 9.5v4H2.5V4h4",
  thread: "M2.5 3h11v7.5h-6L4.5 13v-2.5h-2z",
  review: "M4 1.75h5.5l3 3v9.5H4zM9.5 1.75v3h3M6.25 8h4M6.25 10.75h4",
  check: "M3 8.5l3.2 3.2L13 4.8",
  close: "M4 4l8 8M12 4l-8 8",
} as const;

export function Icon({ d, dash }: { d: keyof typeof PATH; dash?: boolean }) {
  return (
    <svg
      className="insp-svg"
      viewBox="0 0 16 16"
      width="16"
      height="16"
      aria-hidden="true"
      focusable="false"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      strokeDasharray={dash ? "2 1.8" : undefined}
    >
      <path d={PATH[d]} />
    </svg>
  );
}

export function Sec({ uid, name, title, n, quietHead = false, children }: { uid: string; name: string; title: string; n?: string | number; quietHead?: boolean; children: ReactNode }) {
  const id = `${uid}-${name}`;
  return (
    <section className="insp-sec" aria-labelledby={id} data-sec={name}>
      <h3 id={id} className={quietHead ? "sr" : undefined}>
        <span>{title}</span>
        {n ? <span className="num">{n}</span> : null}
      </h3>
      {children}
    </section>
  );
}

export function IdChips({ ids, owner, repo }: { ids: Ids | null; owner: string; repo?: string | null }) {
  if (!ids) return null;
  const text = (ref: string) => repo && ref.startsWith(repo + "#") ? ref.slice(repo.length) : ref;
  const of = owner ? ` for ${owner}` : "";
  const chips = [
    ids.issue && { url: ids.issue.url, text: text(ids.issue.ref), name: `Issue ${ids.issue.ref}${of} ${onForge(ids.issue.url)}` },
    ids.pr && { url: ids.pr.url, text: changeRef(ids.pr), name: `${changeRef(ids.pr)}${of} ${onForge(ids.pr.url)}` },
    ids.parent && { url: ids.parent.url, text: `of ${text(ids.parent.ref)}`, name: `Parent issue ${ids.parent.ref}${of} ${onForge(ids.parent.url)}` },
  ].filter((x): x is { url: string; text: string; name: string } => !!x);
  if (!chips.length) return null;
  return (
    <span className="insp-ids">
      {chips.map((c, i) => (
        <span key={c.text} className="insp-idw">
          {i ? (
            <span className="insp-sep" aria-hidden="true">
              ·
            </span>
          ) : null}
          <ExtLink className="insp-idl" href={c.url} label={c.name} title={c.name}>
            <span className="insp-chip">{c.text}</span>
          </ExtLink>
        </span>
      ))}
    </span>
  );
}

export interface Disclosure {
  open(key: string): boolean;
  peek(key: string): boolean;
  flip(set: "open" | "peek", key: string): void;
}

export const rcKey = (scope: string, pr: TreePr) => `${scope}|${pr.url ?? ""}`;

export function PrPill({ pr, owner, scope, panel, dis }: { pr: TreePr | null | undefined; owner: string; scope: string; panel: string; dis: Disclosure }) {
  const p = livePr(pr);
  if (!p) return null;
  const rc = requestedChanges(p);
  if (!rc) {
    const chip = prChip(p);
    if (!chip) return null;
    return (
      <ExtLink className="insp-prl" href={chip.pr.url} label={`${changeRef(p)} ${chip.said}${owner ? ` for ${owner}` : ""}${forgeTag(p.url)}`}>
        <Mark state={chip.mark} word={`${changeNum(p)} ${chip.word}`} pill />
      </ExtLink>
    );
  }
  const key = rcKey(scope, p);
  const open = dis.open(key);
  const said = `${rcCount(rc.total || rc.items.length, "requested change", "requested changes")} on ${changeRef(p)}`;
  return (
    <span className={`insp-split s-${splitTone(p)}`}>
      <Btn className="insp-rc-tog" expanded={open} controls={panel} label={`${open ? "Hide" : "Show"} ${said}`} onClick={() => dis.flip("open", key)}>
        <Icon d="chevron" />
      </Btn>
      <ExtLink className="insp-rc-pr" href={p.url} label={`Open ${changeRef(p)} ${onForge(p.url)}, changes requested${owner ? ` for ${owner}` : ""}`}>
        <span className="insp-rc-w">{`${changeNum(p)} changes${rc.total ? ` · ${rc.total}` : ""}`}</span>
      </ExtLink>
    </span>
  );
}

export function RcPanel({ pr, scope, id, dis }: { pr: TreePr | null | undefined; scope: string; id: string; dis: Disclosure }) {
  const p = livePr(pr);
  const rc = p ? requestedChanges(p) : null;
  if (!p || !rc || !dis.open(rcKey(scope, p))) return null;
  return <RcBody rc={rc} pr={p.url} n={p.number} k={rcKey(scope, p)} id={id} dis={dis} />;
}

function RcBody({ rc, pr, n, k, id, dis }: { rc: Rc; pr: string; n: number; k: string; id: string; dis: Disclosure }) {
  const u = safeUrl(pr) ?? "";
  const shown = rc.items.length;
  const capped = rc.total !== null && rc.total > shown;
  const f = forgeLabel(u);
  const ref = changeRef({ url: u, number: n });
  return (
    <div className="insp-rc" id={id}>
      <div className="insp-rc-head">
        <span className="insp-rc-n num">{rcCount(rc.total || shown, "requested change", "requested changes")}</span>
        {capped ? <span className="insp-rc-cap num">{`showing ${shown} of ${rc.total}`}</span> : null}
        <ExtLink className="insp-rc-prl" href={u} label={`Open ${ref} on ${f.name}`}>
          {ref}
          <Icon d="external" />
        </ExtLink>
      </div>
      <ul className="insp-rc-list">
        {rc.items.map((it, i) => (
          <RcRow key={String(it.id)} it={it} pr={u} k={k} pid={`${id}-${i}`} dis={dis} />
        ))}
      </ul>
      {capped && rc.total !== null ? (
        <p className="insp-rc-more">
          <span className="num">{`${rcCount(rc.total - shown, "more thread", "more threads")} not shown`}</span>
          <ExtLink href={u} label={`View all requested changes on ${ref} on ${f.name}`}>
            {`View all on ${f.name}`}
          </ExtLink>
        </p>
      ) : null}
    </div>
  );
}

function RcRow({ it, pr, k, pid, dis }: { it: RcItem; pr: string; k: string; pid: string; dis: Disclosure }) {
  const url = safeUrl(it.url) ?? pr;
  const pk = `${k}|${String(it.id)}`;
  const peek = dis.peek(pk);
  const reply = it.reply?.body ? it.reply : null;
  const excerpt = typeof it.excerpt === "string" ? it.excerpt : "";
  const has = !!(excerpt || reply);
  const where = it.path ? it.path + (it.line != null ? `:${it.line}` : "") : `${forgeLabel(url).change} review`;
  return (
    <li className={`insp-rc-i${it.outdated ? " insp-rc-out" : ""}`} data-id={String(it.id)}>
      <span className="insp-rc-ic">
        <Icon d={it.path ? "thread" : "review"} dash={!!it.outdated} />
      </span>
      <div className="insp-rc-main">
        {has ? (
          <Btn className="insp-rc-sum" expanded={peek} controls={pid} onClick={() => dis.flip("peek", pk)}>
            {it.summary}
          </Btn>
        ) : (
          <span className="insp-rc-sum">{it.summary}</span>
        )}
        <div className="insp-rc-meta">
          <ExtLink className="insp-rc-loc" href={url} label={`Open review thread ${where} ${onForge(url)}`}>
            {where}
          </ExtLink>
          {it.author ? <span>{it.author}</span> : null}
          {reply ? <span>replied</span> : null}
          {it.outdated ? <span className="insp-rc-tag">outdated · unresolved</span> : null}
        </div>
        {has ? (
          <div className="insp-rc-peek" id={pid} hidden={!peek}>
            {excerpt ? <p>{excerpt}</p> : null}
            {reply ? (
              <p className="insp-rc-reply">
                <b>{`${reply.author || "reply"}:`}</b> {plain(reply.body ?? "")}
              </p>
            ) : null}
          </div>
        ) : null}
      </div>
      <ExtLink className="insp-rc-go" href={url} label={`Open thread ${onForge(url)}: ${it.summary}`}>
        <Icon d="external" />
      </ExtLink>
    </li>
  );
}
