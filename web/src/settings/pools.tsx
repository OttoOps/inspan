import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { getAt, isObj, pathKey, sameJson, within } from "./conf";
import { SectionLinks } from "./SectionLinks";
import { SectionSummary } from "./SectionSummary";
import type { ConfModel } from "./model";
import { liveLine, renameNote } from "./sections";

function Live({ m, name, index, inline = false }: { m: ConfModel; name: string | null; index: number | null; inline?: boolean }) {
  const { text, tone } = liveLine(m, name, index);
  const Tag = inline ? "span" : "p";
  return (
    <Tag className="conf-live" data-state={tone ?? undefined}>
      {text}
    </Tag>
  );
}

export function PoolsHead({ m, hasPools }: { m: ConfModel; hasPools: boolean }) {
  return (
    <div className="conf-pools-top">
      <p className="meta">A pool routes launches between instances. Choose a shared model or set one for each member.</p>
      {hasPools && <SectionLinks label="Pool controls" links={[["New pool", "#conf-pool-name"], ["Instance reserves", "#conf-reserves"]]} />}
      <div className="conf-pool-head">
        <Live m={m} name={null} index={null} />
        <button className="pbtn quiet" type="button" data-conf="op:pools:refresh" onClick={() => void m.refreshPoolStates()}>
          Refresh states
        </button>
      </div>
    </div>
  );
}

function poolOverview(m: ConfModel, name: string) {
  const path = ["pools", name];
  const key = pathKey(path);
  const pool = getAt(m.draft ?? undefined, path);
  const origin = m.poolOrigin(name);
  const running = m.live?.find((p) => p.pool === origin);
  const problem = !isObj(pool) || !Array.isArray(pool.members) || m.problems().some((e) => within(e.field, key));
  const changed = origin !== name || !sameJson(pool, getAt(m.base ?? undefined, path));
  const model = isObj(pool) && (pool.mixed === true ? "Mixed drivers" : typeof pool.model === "string" && pool.model);
  const strategy = isObj(pool) && typeof pool.strategy === "string" ? pool.strategy : "weighted";
  const count = isObj(pool) && Array.isArray(pool.members) ? pool.members.length : 0;
  const members = running?.members;
  const current = !problem && !changed && !m.liveError && !running?.error && members && count === members.length && count > 0;
  const ready = current ? members.filter((x) => x.state === "ready").length : null;
  const status = ready === null ? `${count} member${count === 1 ? "" : "s"}` : `${ready} of ${count} ready`;
  return {
    problem, changed, status,
    tone: ready === null ? undefined : ready === count ? "ready" : "wait",
    description: [model, strategy].filter(Boolean).join(" · "),
  };
}

export function PoolCard({ m, name, used, renaming, children }: { m: ConfModel; name: string; used: string[]; renaming: boolean; children: ReactNode }) {
  const id = useId();
  const fold = useRef<HTMLDetailsElement>(null);
  const key = pathKey(["pools", name]);
  const { problem, changed, status, tone, description } = poolOverview(m, name);
  const notice = liveLine(m, name, null);
  useLayoutEffect(() => {
    if (fold.current && (problem || changed || renaming)) fold.current.open = true;
  }, [problem, changed, renaming]);
  return (
    <section className="conf-pool conf-inset" aria-labelledby={id}>
      <details ref={fold}>
        <SectionSummary id={id} title={name} description={description}>
          {problem && <span className="conf-err">Needs attention</span>}
          {changed && <span className="conf-live" data-state="wait">Unsaved</span>}
          <span className="conf-live" data-state={tone}>{status}</span>
          {!!used.length && <span className="meta">Used by {used.join(", ")}</span>}
        </SectionSummary>
        <div className="conf-pool-editor">
          <div className="conf-pool-head">
            {!renaming && (
              <button className="pbtn quiet" type="button" data-conf={`op:${key}:rename-open`} aria-label={`Rename pool ${name}`} onClick={() => m.openRename(name)}>
                Rename
              </button>
            )}
            <button className="pbtn quiet" type="button" aria-label={`Remove pool ${name}`} onClick={() => m.removePool(name)}>
              Remove pool
            </button>
          </div>
          {children}
        </div>
      </details>
      {notice.text && <p className="conf-live" data-state={notice.tone ?? undefined}>{notice.text}</p>}
    </section>
  );
}

export function RenameForm({ m, name }: { m: ConfModel; name: string }) {
  const errId = useId();
  const key = pathKey(["pools", name]);
  const note = renameNote(m, name);
  return (
    <form
      className="conf-add conf-group"
      onSubmit={(e) => {
        e.preventDefault();
        m.submitRename(name);
      }}
    >
      <div className="conf-field">
        <span className="conf-name">New name</span>
        <input
          type="text"
          data-conf={`op:${key}:rename`}
          aria-describedby={errId}
          aria-label={`New name for pool ${name}`}
          aria-invalid={m.renameInvalid ? "true" : undefined}
          autoComplete="off"
          spellCheck={false}
          value={m.renameText}
          onChange={(e) => m.typeRename(e.target.value)}
        />
        <p className="meta">
          The ticket, worker and ask settings that use this pool move to the new name when you save. Pick history starts again under the new name.
        </p>
        <p className="meta" hidden={!note}>
          {note}
        </p>
        <p className="conf-err" id={errId} role="alert">
          {m.renameMsg}
        </p>
      </div>
      <button className="pbtn" type="submit">
        Rename
      </button>
      <button className="pbtn quiet" type="button" onClick={() => m.cancelRename(name)}>
        Cancel
      </button>
    </form>
  );
}

export function Members({ m, name, count, list }: { m: ConfModel; name: string; count: number; list: { index: number; body: ReactNode }[] }) {
  const path = ["pools", name, "members"];
  return (
    <ol className="conf-body" aria-label={`Members of ${name}`}>
      {list.map(({ index: i, body }) => {
        const who = `member ${i + 1} of ${name}`;
        const move = (what: "up" | "down") => {
          const to = what === "up" ? i - 1 : i + 1;
          return (
            <button
              className="pbtn quiet"
              type="button"
              data-conf={`op:${pathKey([...path, String(i)])}:${what}`}
              aria-label={`Move ${who} ${what}`}
              aria-disabled={to < 0 || to >= count ? "true" : undefined}
              onClick={() => m.moveMember(name, i, what, count)}
            >
              {what === "up" ? "Up" : "Down"}
            </button>
          );
        };
        return (
          <li className="conf-member" key={i}>
            <div className="conf-pool-head">
              <span className="conf-name">Member {i + 1}</span>
              <Live m={m} name={name} index={i} inline />
              <span className="conf-member-acts">
                {move("up")}
                {move("down")}
                <button className="pbtn quiet" type="button" aria-label={`Remove ${who}`} onClick={() => m.removeMember(name, i)}>
                  Remove
                </button>
              </span>
            </div>
            {body}
          </li>
        );
      })}
    </ol>
  );
}

export function AddMember({ m, name, count }: { m: ConfModel; name: string; count: number }) {
  return (
    <div>
      <button
        className="pbtn"
        type="button"
        data-conf={`op:${pathKey(["pools", name, "members"])}:add`}
        aria-label={`Add a member to ${name}`}
        onClick={() => m.addMember(name, count)}
      >
        Add member
      </button>
    </div>
  );
}

export function NewPool({ m }: { m: ConfModel }) {
  return (
    <>
      <form
        className="conf-add conf-group"
        onSubmit={(e) => {
          e.preventDefault();
          m.addPool();
        }}
      >
        <div className="conf-field">
          <label className="conf-name" htmlFor="conf-pool-name">
            New pool name
          </label>
          <input
            type="text"
            id="conf-pool-name"
            data-conf="op:pools:name"
            aria-describedby="conf-pool-name-err"
            aria-invalid={m.newPoolInvalid ? "true" : undefined}
            autoComplete="off"
            spellCheck={false}
            value={m.newPool}
            onChange={(e) => m.typeNewPool(e.target.value)}
          />
        </div>
        <button className="pbtn" type="submit">
          Add pool
        </button>
      </form>
      <p className="conf-err" id="conf-pool-name-err" role="alert">
        {m.newPoolMsg}
      </p>
    </>
  );
}
