import { taskTitle } from "../panes/glanceBrief";

export function TaskTitle({ text, shared }: { text: string; shared?: string | undefined }) {
  const rest = taskTitle(text);
  const at = text.endsWith(rest) ? text.length - rest.length : 0;
  if (shared && text.slice(at).startsWith(shared)) {
    return (
      <>
        {at ? <span className="sr">{text.slice(0, at)}</span> : null}
        <span className="ttl">
          <span className="ttl-shared">{shared}</span>
          {text.slice(at + shared.length)}
        </span>
      </>
    );
  }
  if (!at) return <>{text}</>;
  return (
    <>
      <span className="sr">{text.slice(0, at)}</span>
      <span className="ttl">{rest}</span>
    </>
  );
}

export function Ago({ text }: { text: string }) {
  const at = text.search(/ \d+m$/);
  return at < 0 ? (
    <>{text}</>
  ) : (
    <>
      {text.slice(0, at)}
      <span className="sr">{text.slice(at)}</span>
    </>
  );
}

export function ShortName({ full, short, raw = false }: { full: string; short: string; raw?: boolean }) {
  const at = short ? full.toLowerCase().indexOf(short.toLowerCase()) : -1;
  if (at < 0 || short.length === full.length) return <>{full}</>;
  const before = full.slice(0, at);
  const after = full.slice(at + short.length);
  return (
    <>
      {before ? <span className="sr">{before}</span> : null}
      <span className={raw ? undefined : "ttl"}>{full.slice(at, at + short.length)}</span>
      {after ? <span className="sr">{after}</span> : null}
    </>
  );
}
