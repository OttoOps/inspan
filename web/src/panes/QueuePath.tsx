import { useRef, useState } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import { useGlide } from "../layout/glide";
import { useInspector } from "./inspect";
import { Mark } from "./Mark";
import { refKey, shortRef } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import { waitSentence } from "./queue";
import { pathOf, type Releases } from "./queueMap";

const MAX_NODES = 3;

interface Props {
  map: Releases;
  root: GraphNode;
  select: (id: string | null) => void;
  pinned: boolean;
  inSlot: boolean;
}

export function QueuePath({ map, root, select, pinned, inSlot }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [opened, setOpened] = useState<string | null>(null);
  const { inspect } = useInspector();
  const targetOf = useNodeTarget();
  const { direct, free, later, upstream } = pathOf(map, root.id);
  const headline = map.best !== root ? "Selected issue" : free.size ? "Unblocks the most" : "Bottleneck";
  const issue = map.issues.get(refKey(root.id));
  const follow = (id: string | null) => {
    box.current?.focus({ preventScroll: true });
    select(id);
  };
  const name = (id: string) => map.nodes.get(id)?.label || map.issues.get(id)?.label || shortRef(id);
  useGlide({ root: box, rows: "[data-key]", signature: JSON.stringify([root.id, upstream, direct, later]) });
  const nodes = (ids: string[], arm: string) => {
    const key = `${root.id}:${arm}`;
    const shown = ids.length > MAX_NODES && opened !== key ? ids.slice(0, MAX_NODES - 1) : ids;
    const more = ids.length - shown.length;
    return (
      <div className="qp-list">
        {shown.map(id => {
          const node = map.nodes.get(id);
          const text = [node?.id ?? id, node?.title ?? map.issues.get(id)?.title].filter(Boolean).join(" · ");
          return node ? (
            <button className="qp-node" data-key={id} type="button" key={id} title={text} aria-label={`Trace ${text}`} onClick={() => follow(node.id)}>{name(id)}</button>
          ) : <span className="qp-node" key={id}>{name(id)}</span>;
        })}
        {more ? <button className="qp-node" type="button" aria-label={`Show ${more} more`} onClick={() => {
          box.current?.focus({ preventScroll: true });
          setOpened(key);
        }}>+{more}</button> : null}
      </div>
    );
  };
  const split = direct.filter(id => !free.has(id));
  const held = split.every(id => map.closures.has(id) && (map.up.get(id)?.size ?? 0) > 1);
  const splitLabel = held ? "still blocked" : `${free.size ? "other " : ""}dependent${split.length === 1 ? "" : "s"}`;
  return (
    <div className="qp" ref={box} data-slot={inSlot || undefined} role="region" aria-label="Issue dependencies" tabIndex={-1}>
      {inSlot ? (
        <div className="qp-root qp-inline" data-key={refKey(root.id)}>
          <div className="qp-h">
            <Mark state={direct.length ? "alert" : "idle"} word={direct.length ? headline : "No dependents"} />
            <span className="qp-own">{root.label}</span>
          </div>
          {root.title ? <button type="button" className="qp-own qp-own-t" onClick={e => inspect(targetOf(root), e.currentTarget)}>{root.title}</button> : null}
          {upstream.length ? <div className="qp-wait">Waits on {nodes(upstream, "up")}</div> : null}
        </div>
      ) : (
        <div className="qp-root" data-key={refKey(root.id)}>
          <div className="qp-h">
            <Mark state={direct.length ? "alert" : "idle"} word={headline} />
            <span>{root.label}</span>
          </div>
          <button className="qm-title" type="button" onClick={e => inspect(targetOf(root), e.currentTarget)}>
            {root.title || root.label}
          </button>
          {upstream.length ? <div className="qp-wait">Waits on {nodes(upstream, "up")}</div> : null}
          {issue?.wait && !map.closures.has(refKey(root.id)) ? <p className="meta">{waitSentence(issue.wait)}</p> : null}
        </div>
      )}
      {direct.length ? (
        <div className="qp-effects">
          {free.size ? <div className="qp-arm"><b>{free.size} unblocked on close</b>{nodes([...free], "free")}</div> : null}
          {split.length ? <div className="qp-arm"><b>{split.length} {splitLabel}</b>{nodes(split, "split")}</div> : null}
          {later.length ? <div className="qp-arm"><b>{later.length} downstream</b>{nodes(later, "later")}</div> : null}
        </div>
      ) : inSlot ? null : <p className="meta">No dependent issues</p>}
      {pinned ? <button type="button" className="ni-btn qp-reset" data-quiet="" onClick={() => follow(null)}>Reset focus</button> : null}
    </div>
  );
}
