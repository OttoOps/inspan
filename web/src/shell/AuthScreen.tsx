import { useEffect, useRef } from "react";
import type { ApiError } from "../api/errors";
import { authView } from "./auth";
import "./auth.css";

export function AuthScreen({ error, everConnected }: { error: ApiError; everConnected: boolean }) {
  const view = authView(error.status, error.data, everConnected, window.location.pathname);
  const heading = useRef<HTMLHeadingElement>(null);
  const shown = `${view.title}. ${view.desc}`;

  useEffect(() => {
    const before = document.title;
    document.title = `${view.title} - Inspan`;
    heading.current?.focus();
    return () => {
      document.title = before;
    };
  }, [view.title]);

  const [lead, tail] = view.login ? view.desc.split(view.login) : [view.desc, ""];

  return (
    <section className="auth-screen" aria-labelledby="auth-title">
      <p className="sr" role="alert">
        {shown}
      </p>
      <div className="auth-card">
        <h1 id="auth-title" ref={heading} tabIndex={-1}>
          {view.title}
        </h1>
        <p className="auth-desc">
          {view.login ? (
            <>
              {lead}
              <code>{view.login}</code>
              {tail}
            </>
          ) : (
            view.desc
          )}
        </p>
        {view.hint ? <p className="auth-hint">{view.hint}</p> : null}
        {view.cmd ? <code className="auth-cmd">{view.cmd}</code> : null}
        {view.detail ? <p className="auth-detail">{view.detail}</p> : null}
        <div className="auth-acts">
          {view.pairHref ? (
            <a className="pbtn auth-go" href={view.pairHref}>
              Open pairing page
            </a>
          ) : null}
          <button type="button" className={view.pairHref ? "pbtn" : "pbtn auth-go"} onClick={() => window.location.reload()}>
            Try again
          </button>
        </div>
      </div>
    </section>
  );
}
