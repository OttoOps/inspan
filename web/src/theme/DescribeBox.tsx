import { useId, useState, type ReactNode } from "react";
import type { ThemeEntry } from "./picker";
import { Wireframe } from "./Wireframe";

export interface DescribeRequest {
  id: string;
  thread: string | null;
  link: string | null;
  at: string;
  text: string;
}

export interface DescribeBoxProps {
  request: DescribeRequest | null;
  draft: ThemeEntry | null;
  dark: boolean;
  sending: boolean;
  busy: boolean;
  error: string;
  notice: readonly ThemeEntry[];
  onSend: (text: string) => void;
  onApply: () => void;
  onDiscard: () => void;
  onStop: () => void;
}

function threadLink(request: DescribeRequest, text: string): ReactNode {
  return request.link ? (
    <a href={request.link} target="_blank" rel="noreferrer">
      {text}
    </a>
  ) : (
    text
  );
}

function proposer(request: DescribeRequest, draft: ThemeEntry): ReactNode {
  const thread = draft.proposal?.thread ?? null;
  if (thread !== null && thread === request.thread) return threadLink(request, "the agent working on this request");
  if (thread !== null) return `thread ${thread}`;
  return "an agent that named no thread";
}

function noticeText(drafts: readonly ThemeEntry[]): string {
  const names = drafts.slice(0, 2).map((d) => d.name);
  const more = drafts.length > 2 ? ` and ${drafts.length - 2} more` : "";
  const what = drafts.length === 1 ? `a draft theme, ${names[0]}` : `draft themes: ${names.join(", ")}${more}`;
  return `An agent proposed ${what}. Pick a draft in Your themes to apply it.`;
}

export function DescribeBox({ request, draft, dark, sending, busy, error, notice, onSend, onApply, onDiscard, onStop }: DescribeBoxProps) {
  const [text, setText] = useState("");
  const id = useId();
  if (request) {
    return (
      <section className="tp-ai" aria-label="Describe a change">
        {draft ? (
          <div className="tp-ai-draft">
            <Wireframe palette={draft.theme[dark ? "dark" : "light"]} />
            <span className="tp-ai-text">
              <span className="tp-ai-name">{draft.name}</span>
              <span className="tp-ai-by">Proposed by {proposer(request, draft)}.</span>
            </span>
          </div>
        ) : (
          <p className="tp-ai-wait" role="status">
            Asked {threadLink(request, "an agent")} for “{request.text}”. Its draft shows here.
          </p>
        )}
        {error ? (
          <p className="tp-note is-fail" role="alert">
            {error}
          </p>
        ) : null}
        <div className="tp-ai-acts">
          {draft ? (
            <>
              <button type="button" className="pbtn quiet" disabled={busy} onClick={onDiscard}>
                Discard
              </button>
              <button type="button" className="pbtn tp-ai-apply" disabled={busy} onClick={onApply}>
                Apply
              </button>
            </>
          ) : (
            <button type="button" className="pbtn quiet" disabled={busy} onClick={onStop}>
              Stop waiting
            </button>
          )}
        </div>
      </section>
    );
  }
  return (
    <section className="tp-ai" aria-label="Describe a change">
      <form
        className="tp-ai-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!text.trim() || sending) return;
          onSend(text.trim());
          setText("");
        }}
      >
        <label className="sr" htmlFor={id}>
          Describe a change
        </label>
        <input
          id={id}
          className="tp-search tp-ai-input"
          type="text"
          placeholder="Describe a change: warmer, more contrast…"
          autoComplete="off"
          value={text}
          disabled={sending}
          onChange={(e) => setText(e.target.value)}
        />
        <button type="submit" className="pbtn" disabled={sending || !text.trim()}>
          {sending ? "Asking…" : "Ask"}
        </button>
      </form>
      {error ? (
        <p className="tp-note is-fail" role="alert">
          {error}
        </p>
      ) : null}
      {notice.length > 0 ? <p className="tp-note tp-ai-notice">{noticeText(notice)}</p> : null}
    </section>
  );
}
