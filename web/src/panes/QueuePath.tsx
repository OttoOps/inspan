import { useRef } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import { useGlide } from "../layout/glide";
import { useInspector } from "./inspect";
import { Mark } from "./Mark";
import { refKey, shortRef } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import { waitSentence } from "./queue";
import { pathOf, type Releases } from "./queueMap";

interface Props {
  map: Releases;
  root: GraphNode;
  select: (id: string | null) => void;
  pinned: boolean;
  inSlot: boolean;
}

export function QueuePath({ map, root, select, pinned, inSlot }: Props) {
  const box = useRef<HTMLDivElement>(null);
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
  const nodes = (ids: string[]) => (
    <div className="qp-list">
      {ids.map(id => {
        const node = map.nodes.get(id);
        const text = [node?.id ?? id, node?.title ?? map.issues.get(id)?.title].filter(Boolean).join(" · ");
        return node ? (
          <button className="qp-node" data-key={id} type="button" key={id} title={text} aria-label={`Trace ${text}`} onClick={() => follow(node.id)}>{name(id)}</button>
        ) : <span className="qp-node" key={id}>{name(id)}</span>;
      })}
    </div>
  );
  const split = direct.filter(id => !free.has(id));
  const held = split.every(id => map.closures.has(id) && (map.up.get(id)?.size ?? 0) > 1);
  const splitLabel = held ? "still blocked" : `${free.size ? "other " : ""}direct dependent${split.length === 1 ? "" : "s"}`;
  return (
    <div className="qp" ref={box} data-slot={inSlot || undefined} role="region" aria-label="Issue dependencies" tabIndex={-1}>
      <div className="qp-root" data-key={refKey(root.id)}>
        <div className="qp-h">
          <Mark state={direct.length ? "alert" : "idle"} word={headline} />
          {inSlot && free.size ? null : <span>{root.label}</span>}
        </div>
        <button className="qm-title" type="button" onClick={e => inspect(targetOf(root), e.currentTarget)}>
          {inSlot && free.size ? `When ${root.label} closes` : root.title || root.label}
        </button>
        {upstream.length ? <div className="qp-wait">Waits on {nodes(upstream)}</div> : null}
        {issue?.wait && !map.closures.has(refKey(root.id)) ? <p className="meta">{waitSentence(issue.wait)}</p> : null}
      </div>
      {direct.length ? (
        <div className="qp-effects">
          {free.size ? <div className="qp-arm"><b>{free.size} unblocked on close</b>{nodes([...free])}</div> : null}
          {split.length ? <div className="qp-arm"><b>{split.length} {splitLabel}</b>{nodes(split)}</div> : null}
          {later.length ? <div className="qp-arm"><b>{later.length} further downstream</b>{nodes(later)}</div> : null}
        </div>
      ) : <p className="meta">No dependent issues</p>}
      {pinned ? <button type="button" className="ni-btn" data-quiet="" onClick={() => follow(null)}>Reset focus</button> : null}
    </div>
  );
}
