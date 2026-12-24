import type { ReactNode } from "react";
import type { PlanLaunch } from "../api/generated/PlanLaunch";
import type { PlanModel } from "../api/generated/PlanModel";
import type { PlanPr } from "../api/generated/PlanPr";
import type { SplitPlan } from "../api/generated/SplitPlan";
import { T3Link } from "../inspector/parts";
import { Inlines } from "./Markdown";
import { mdLine, plain } from "./markdown";
import { safeUrl } from "./needs";
import "./needs.css";
import "./splitSummary.css";

const Md = ({ text }: { text: string }) => <Inlines line={mdLine(text)} />;

const Flag = ({ word, text }: { word: string; text: string }) => (
  <span className="sp-flag">
    {" · "}
    <strong>{word}:</strong> <Md text={text} />
  </span>
);

function modelWhat(m: PlanModel): string {
  if (m.state === "deferred" || m.state === "none") return m.detail ?? m.state;
  const what = m.model ? (m.effort ? `${m.model}, effort ${m.effort}` : m.model) : m.pool ? "" : "model not known";
  let t = m.pool ? (what ? `pool \`${m.pool}\`: ${what}` : `pool \`${m.pool}\``) : what;
  if (m.instance) t += ` on \`${m.instance}\``;
  if (m.detail) t += `; ${m.detail}`;
  return m.state === "unavailable" ? `unavailable: ${t}` : t;
}

export function ModelText({ m }: { m: PlanModel }) {
  return (
    <>
      <Md text={modelWhat(m)} />
      <span className="sp-src">{` · selected by ${m.source}`}</span>
      {m.fallback ? <Flag word="Not applied" text={m.fallback} /> : null}
      {m.warning ? <Flag word="Warning" text={m.warning} /> : null}
    </>
  );
}

function launchWhat(l: PlanLaunch): string {
  let t = l.model ? (l.effort ? `${l.model}, effort ${l.effort}` : l.model) : "an unreported model";
  if (l.instance) t += ` on \`${l.instance}\``;
  if (l.pool) t += `, picked from pool \`${l.pool}\`${l.pick ? ` (${l.pick})` : ""}`;
  if (l.skipped.length) t += `; skipped ${l.skipped.join(", ")}`;
  return t;
}

function Launch({ l, n }: { l: PlanLaunch; n: number }) {
  const link = safeUrl(l.link);
  return (
    <span className="sp-launch" data-differs={l.differences.length ? "true" : undefined}>
      <Md text={launchWhat(l)} />
      {l.atLocal ? <span className="sp-src">{` · ${l.atLocal}`}</span> : null}
      {l.differences.length ? <Flag word="Differs from the plan" text={l.differences.join("; ")} /> : <span className="sp-src"> · as planned</span>}
      {l.notes.length ? (
        <span className="sp-src">
          {" · "}
          <Md text={l.notes.join("; ")} />
        </span>
      ) : null}
      {link ? (
        <>
          {" · "}
          <T3Link href={link} label={`Open the PR ${n} worker thread`}>
            Open worker
          </T3Link>
        </>
      ) : null}
    </span>
  );
}

function Row({ k, children }: { k: string; children: ReactNode }) {
  return (
    <>
      <dt>{k}</dt>
      <dd>{children}</dd>
    </>
  );
}

function Pr({ p, plan }: { p: PlanPr; plan: SplitPlan }) {
  const differs = (what: string) => p.differs.includes(what);
  const launches = plan.launches.filter((l) => l.pr === p.n);
  return (
    <li data-pr={p.n}>
      <strong>
        <Md text={p.title} />
      </strong>
      <dl className="md-kv">
        <Row k="Branch">
          <code>{p.branch}</code>
        </Row>
        <Row k="Scope">
          <Md text={p.scope} />
        </Row>
        <Row k="Acceptance">
          <Md text={p.acceptance} />
        </Row>
        {p.subIssue ? <Row k="Sub-issue">{p.subIssue}</Row> : null}
        {p.dependsOn.length ? <Row k="Depends on">{p.dependsOn.join(", ")}</Row> : null}
        {p.profile ? <Row k="Profile">{p.profile.source ? `${p.profile.name} (${p.profile.source})` : p.profile.name}</Row> : null}
        {differs("worker") || !plan.worker ? (
          <Row k="Worker (planned)">
            <ModelText m={p.worker} />
          </Row>
        ) : null}
        {differs("reviewer") || !plan.reviewer ? (
          <Row k={`Reviewer (${p.reviewer.state})`}>
            <ModelText m={p.reviewer} />
          </Row>
        ) : null}
        {differs("review") ? <Row k="Review">{p.review ?? "none"}</Row> : null}
        {p.passes.length ? <Row k="Passes">{p.passes.join(", ")}</Row> : null}
        {differs("publishing passes") ? <Row k="Publishing passes">{p.publishing.length ? p.publishing.join(", ") : "none"}</Row> : null}
        {launches.map((l) => (
          <Row key={`${l.thread}:${l.at}`} k="Launched">
            <Launch l={l} n={p.n} />
          </Row>
        ))}
      </dl>
    </li>
  );
}

export function SplitSummary({ plan }: { plan: SplitPlan }) {
  const n = plan.prs.length;
  const every = n === 1 ? "" : ", every PR";
  return (
    <div className="md nc-md sp" data-plan={plan.id}>
      <p className="sp-head">
        {`Plan ${plan.id}${plan.label ? ` for ${plain(plan.label)}` : ""}: ${n} PR${n === 1 ? "" : "s"}, in merge order`}
        {plan.atLocal ? <span className="sp-src">{` · made ${plan.atLocal}`}</span> : null}
      </p>
      <ol className="sp-prs" aria-label="PRs in merge order">
        {plan.prs.map((p) => (
          <Pr key={p.n} p={p} plan={plan} />
        ))}
      </ol>
      <h4 className="md-h">Models</h4>
      <dl className="md-kv">
        <Row k={`Ticket lead (${plan.lead.state})`}>
          <ModelText m={plan.lead} />
        </Row>
        <Row k={`Worker (planned${every})`}>{plan.worker ? <ModelText m={plan.worker} /> : "differs by PR, listed under each PR"}</Row>
        <Row k={plan.reviewer ? `Reviewer (${plan.reviewer.state}${every})` : "Reviewer"}>{plan.reviewer ? <ModelText m={plan.reviewer} /> : "differs by PR, listed under each PR"}</Row>
      </dl>
      <h4 className="md-h">Settings</h4>
      <dl className="md-kv">
        {plan.settings.map((s) => (
          <Row key={s.label} k={s.label}>
            <Md text={s.value} />
            {s.how !== "explicit" ? <span className="sp-how">{s.how}</span> : null}
          </Row>
        ))}
      </dl>
      <h4 className="md-h">Approval</h4>
      <ul aria-label="What approval does">
        {plan.approval.map((a) => (
          <li key={a}>
            <Md text={a} />
          </li>
        ))}
      </ul>
      {plan.warnings.length ? (
        <>
          <h4 className="md-h">Warnings</h4>
          <ul className="sp-warn">
            {plan.warnings.map((w) => (
              <li key={w}>
                <Md text={w} />
              </li>
            ))}
          </ul>
        </>
      ) : null}
    </div>
  );
}
