import { useState } from "react";
import type { ExceptionChoice } from "../api/board";
import type { ExceptionCard } from "../api/generated/ExceptionCard";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardStore } from "../store/react";
import { plainWithUrls } from "./markdown";

export function exceptionAction({ scope }: ExceptionCard) {
  return scope.kind === "githubPush" ? `Push ${scope.branch} as @${scope.login}?` : plainWithUrls(scope.action);
}

export function ReviewException({ request, disabled, onReview, inspector = false }: {
  request: ExceptionCard;
  disabled: boolean;
  onReview: (from: HTMLButtonElement) => void;
  inspector?: boolean;
}) {
  const choices = request.scope.kind === "githubPush" ? "Push once or deny" : "Approve once or deny";
  return (
    <button
      type="button"
      className={inspector ? "insp-ans" : "nc-btn nc-answer"}
      disabled={disabled}
      data-meaning=""
      aria-label="Review exception"
      aria-description={choices}
      aria-haspopup="dialog"
      onClick={(e) => onReview(e.currentTarget)}
    >
      <span className="nc-opt-text">Review exception</span>
      <span className={inspector ? "insp-ans-sub" : "nc-meaning"}>{choices}</span>
    </button>
  );
}

function AsWritten({ name, text }: { name: string; text: string }) {
  return plainWithUrls(text) === text ? null : <><dt>{name} as written</dt><dd dir="auto"><code>{text}</code></dd></>;
}

interface Props {
  card: PlacedCard;
  request: ExceptionCard;
  now: number;
  blocked: boolean;
}

export function ExceptionDecision({ card, request, now, blocked }: Props) {
  const store = useBoardStore();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState("");
  const { scope, expiresAt, review } = request;
  const push = scope.kind === "githubPush";
  const deadline = new Date(expiresAt);
  const expired = !Number.isFinite(deadline.getTime()) || deadline.getTime() <= now;
  const disabled = busy || blocked || !!result;
  const unavailable = () => {
    if (expired) return "This request has expired.";
    if (blocked) return "Waiting for the board to reconnect.";
    if (push && !review) return "The commit review is missing. Request a new card.";
    return "";
  };
  const decide = async (choice: ExceptionChoice) => {
    if (disabled || (choice !== "deny" && unavailable())) return;
    setBusy(true);
    setError("");
    try {
      setResult(await store.decideException(card, choice));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the decision. Check the board.");
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="nc-decide nc-exception" aria-label="Review one-time exception">
      {!push ? <h3>Allow this action once?</h3> : null}
      <p className="nc-dlg-ask" dir="auto">
        {push ? `${scope.before === "new" ? "Create a branch" : "Fast-forward this branch"} as @${scope.login}?` : exceptionAction(request)}
      </p>
      <dl>
        {push ? (
          <>
            <dt>Remote</dt><dd><code>github.com/{scope.repo}</code></dd>
            <dt>Branch</dt><dd><code>{scope.branch}</code></dd>
            <dt>Before</dt><dd><code>{scope.before === "new" ? "Must be absent" : scope.before}</code></dd>
            <dt>Push</dt><dd><code>{scope.head}</code></dd>
            {review && scope.before === "new" ? <><dt>Base</dt><dd><code>{review.base}</code></dd></> : null}
            {review ? (
              <>
                <dt>Changes</dt>
                <dd>{review.commits} {review.commits === 1 ? "commit" : "commits"}, {review.files} {review.files === 1 ? "file" : "files"} in the final diff</dd>
              </>
            ) : null}
          </>
        ) : (
          <>
            <AsWritten name="Action" text={scope.action} />
            <dt>Target</dt><dd dir="auto">{plainWithUrls(scope.target)}</dd>
            <AsWritten name="Target" text={scope.target} />
          </>
        )}
        <dt>Why now</dt>
        <dd dir="auto">{plainWithUrls(scope.reason)}</dd>
        <dt>Expires</dt>
        <dd><time dateTime={expiresAt}>{deadline.toLocaleString()}</time></dd>
      </dl>
      {push && review?.workflows ? (
        <p><strong>This includes workflow changes.</strong> They can run before PR review. Review the commits in the thread before pushing.</p>
      ) : null}
      <p className="nc-dlg-meta">
        {push
          ? "Inspan checks the default branch before pushing. Git locks only the branch tip. Keep branch protection on. See Activity for the result. The agent gets no account access."
          : "Only the requesting thread can claim this decision, once within one hour. It gets no account access. The usual rules still apply to every other action."}
      </p>
      {!result && !busy ? (
        <p className="nc-dlg-meta">Deny closes the request and asks the thread to follow the usual rules. Close leaves it pending.</p>
      ) : null}
      <div className="nc-exception-choices">
        <button type="button" className="nc-btn nc-quiet" disabled={disabled} onClick={() => void decide("deny")}>Deny</button>
        <button type="button" className="nc-btn nc-answer" disabled={disabled || !!unavailable()} onClick={() => void decide(push ? "push" : "approve")}>
          {push ? `Push once as @${scope.login}` : "Approve once"}
        </button>
      </div>
      {error ? <p role="alert" className="nc-err">{error}</p> : null}
      <p className="nc-dlg-meta" role="status">{result || (busy ? "Saving decision…" : unavailable())}</p>
    </section>
  );
}
