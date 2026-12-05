import { useId, type ReactNode } from "react";
import { pathKey } from "./conf";
import type { ConfModel } from "./model";
import { liveLine, renameNote } from "./sections";

export function Live({ m, name, index, inline = false }: { m: ConfModel; name: string | null; index: number | null; inline?: boolean }) {
  const { text, tone } = liveLine(m, name, index);
  const Tag = inline ? "span" : "p";
  return (
    <Tag className="conf-live" data-state={tone ?? undefined}>
      {text}
    </Tag>
  );
}

export function PoolsHead({ m }: { m: ConfModel }) {
  return (
    <div className="conf-pool-head">
      <Live m={m} name={null} index={null} />
      <button className="pbtn quiet" type="button" data-conf="op:pools:refresh" onClick={() => void m.refreshPoolStates()}>
        Refresh states
      </button>
    </div>
  );
}

export function PoolCard({ m, name, used, renaming, children }: { m: ConfModel; name: string; used: string[]; renaming: boolean; children: ReactNode }) {
  const id = useId();
  const key = pathKey(["pools", name]);
  return (
    <section className="conf-pool" aria-labelledby={id}>
      <div className="conf-pool-head">
        <h4 id={id}>{name}</h4>
        {used.map((label) => (
          <span className="meta" key={label}>
            {label}
          </span>
        ))}
        {renaming ? null : (
          <button className="pbtn quiet" type="button" data-conf={`op:${key}:rename-open`} aria-label={`Rename pool ${name}`} onClick={() => m.openRename(name)}>
            Rename
          </button>
        )}
        <button className="pbtn quiet" type="button" aria-label={`Remove pool ${name}`} onClick={() => m.removePool(name)}>
          Remove pool
        </button>
      </div>
      {children}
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
