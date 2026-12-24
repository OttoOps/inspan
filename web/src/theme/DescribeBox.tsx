import { useEffect, useId, useImperativeHandle, useRef, useState, type ReactNode, type Ref } from "react";
import { plain } from "../panes/markdown";
import type { ThemeEntry } from "./picker";
import { Wireframe } from "./Wireframe";

export interface DescribeRequest {
  id: string | null;
  launch: string | null;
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
  answer: string | null;
  onSend: (text: string) => Promise<boolean>;
  onApply: (draft: ThemeEntry) => void;
  onDiscard: (draft: ThemeEntry) => void;
  onStop: () => void;
  focusRef?: Ref<DescribeFocus>;
}

export interface DescribeFocus {
  focus: () => void;
}

export const RECAP_MAX = 120;

function recap(text: string): string {
  const shown = plain(text);
  const chars = [...shown];
  return chars.length > RECAP_MAX ? `${chars.slice(0, RECAP_MAX).join("").trimEnd()}…` : shown;
}

function threadLink(request: DescribeRequest, text: string): ReactNode {
  if (request.link) {
    return (
      <a href={request.link} target="_blank" rel="noreferrer">
        {text}
      </a>
    );
  }
  return request.thread ? `${text} in thread ${request.thread}` : text;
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

export function DescribeBox({ request, draft, dark, sending, busy, error, notice, answer, onSend, onApply, onDiscard, onStop, focusRef }: DescribeBoxProps) {
  const [text, setText] = useState("");
  const id = useId();
  const root = useRef<HTMLElement>(null);
  const field = useRef<HTMLInputElement>(null);
  useImperativeHandle(focusRef, () => ({ focus: () => (field.current ?? root.current)?.focus() }), []);
  const stage = request ? `${request.id ?? request.at}:${draft?.key ?? ""}:${answer === null ? "" : "done"}` : "idle";
  useEffect(() => {
    const at = document.activeElement;
    if (at === null || at === document.body) root.current?.focus();
  }, [stage]);
  if (request) {
    return (
      <section ref={root} tabIndex={-1} className="tp-ai" aria-label="Describe a change">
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
            {answer === null ? (
              <>
                Asked {threadLink(request, "an agent")} for “{recap(request.text)}”. Its draft shows here.
              </>
            ) : (
              <>
                {threadLink(request, "The agent")} finished without a draft for “{recap(request.text)}”{answer ? `: ${recap(answer)}` : "."}
              </>
            )}
          </p>
        )}
        {error ? (
          <p className="tp-note is-fail" role="alert">
            {error}
          </p>
        ) : null}
        <div className="tp-ai-acts" key={draft ? `${draft.key}@${draft.version ?? ""}` : "wait"}>
          {draft ? (
            <>
              <button type="button" className="pbtn quiet" disabled={busy} onClick={onStop}>
                Stop waiting
              </button>
              <button type="button" className="pbtn quiet" disabled={busy} onClick={() => onDiscard(draft)}>
                Discard
              </button>
              <button type="button" className="pbtn tp-ai-apply" disabled={busy} onClick={() => onApply(draft)}>
                Apply
              </button>
            </>
          ) : (
            <button type="button" className="pbtn quiet" disabled={busy} onClick={onStop}>
              {answer === null ? "Stop waiting" : "Dismiss"}
            </button>
          )}
        </div>
      </section>
    );
  }
  return (
    <section ref={root} tabIndex={-1} className="tp-ai" aria-label="Describe a change">
      <form
        className="tp-ai-form"
        onSubmit={(e) => {
          e.preventDefault();
          const asked = text.trim();
          if (!asked || sending) return;
          void onSend(asked).then((sent) => {
            if (sent) setText((now) => (now.trim() === asked ? "" : now));
          });
        }}
      >
        <label className="sr" htmlFor={id}>
          Describe a change
        </label>
        <input
          ref={field}
          id={id}
          className="tp-search tp-ai-input"
          type="text"
          placeholder="Describe a change: warmer, more contrast…"
          autoComplete="off"
          maxLength={2000}
          value={text}
          readOnly={sending}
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
