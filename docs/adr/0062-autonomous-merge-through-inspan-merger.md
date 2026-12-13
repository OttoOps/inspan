---
status: accepted
date: 2026-12-13
---

# Autonomous merge through `gate: "never"` and `inspan-merger`

## Context and problem statement

ADR 0007 introduced `delivery.steps` with `gate` values `"always"`, `"chain"`,
and `"never"`, and ADR 0015 moved `wf.pr ready` handling into the service so
ready pull requests open a merge card on the board without a ticket turn.

However, `src/wf_pr.rs` never checked the builtin `merge` stage's `gate`
field: even when a repository configured
`{"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}`, the
service still opened a human merge card on the board and waited for a person
to click `merge`.

Repositories that already enforce independent pre-PR review (`review-loop`),
automated PR AI review (`ai-review` via CodeRabbit, HeyDeer, or Codex),
required CI checks, DCO signoff, and `CODEOWNERS` protection on sensitive
paths want first-party ticket PRs to land without blocking on a manual merge
click, while still refusing to merge anything that lacks verified provenance,
has unaddressed Critical/High AI-review findings, or hits a forge/human
guardrail.

## Decision drivers

- Honor `gate: "never"` on the builtin `merge` delivery stage without adding a
  new config schema or breaking existing `gate: "always"` repositories.
- Never let a PR merge blindly just because required CI checks are green:
  require explicit provenance (first-party origin + `review-loop` sign-off
  notation) and an automated PR AI-reviewer pass (with Critical/High findings
  fixed or tracked in a filed issue, unless the reviewer is credit-limited or
  throttled).
- Keep the verification checklist in a dedicated bundled skill
  (`inspan-merger`) rather than bloating `inspan-ticket` or hardcoding
  heuristic prose checks in Rust.
- Preserve forge-enforced human gates (`CODEOWNERS`, required `ai-review`
  status, unresolved threads): when autonomous merge cannot safely proceed,
  fall back to the normal human `gate: "merge"` board card with the exact
  reason.
- Keep workers unable to merge; only the ticket thread runs `inspan-merger`
  and calls `wf.merge`.

## Considered options

1. Route `wf.pr ready` to the ticket thread when the builtin `merge` stage has
   `gate: "never"`, and ship a dedicated bundled `inspan-merger` skill that the
   ticket invokes before calling `wf.merge` (or falling back to a human merge
   card).
2. Auto-merge directly inside `src/wf_pr.rs` in Rust with no ticket turn.
3. Require repositories to replace the builtin `merge` stage with a custom
   non-builtin skill stage and keep `src/wf_pr.rs` unchanged.

## Decision outcome

Chosen: option 1.

- **Service routing (`src/wf_pr.rs`).** `plan()` now checks `first.gate` on
  the builtin `merge` stage. When `first.gate == "never"`, `wf.pr ready` (both
  direct calls and reconcile retries once pending checks finish) does not open
  a human merge card on the board. Instead, it routes the `ready` event to the
  ticket thread through the existing `fallback` path, preserving any forge
  merge block (`BLOCKED` / `BEHIND`) in the wake body and keeping the worker's
  `merge` gate set while the ticket evaluates it.
- **Bundled `inspan-merger` skill (`skills/inspan-merger/SKILL.md`).** The
  ticket invokes `inspan-merger` at `Ready to merge` whenever the active
  builtin `merge` stage has `gate: "never"` (excluding recovery targeted-fix
  PRs). `inspan-merger` reads the PR fresh from the forge and verifies three
  gates before permitting `wf.merge`:
  1. **Origin, co-author signoff, and provenance:** same-repository branch
     from a trusted first-party author (never an external fork), matching
     `Signed-off-by` trailers for any human `Co-authored-by` trailers, an
     explicit `Reviewed with review-loop: <N> rounds ...` notation (`N >= 1`),
     and a completed provenance section.
  2. **PR AI reviewer and findings disposition:** at least one completed pass
     by the configured PR AI reviewer (HeyDeer verified by `app.slug`,
     CodeRabbit, or Codex) with every Critical or High/Major finding addressed
     either by a fix commit or (for non-security findings) a filed follow-up
     issue linked in the resolved thread - unless a maintainer skip or
     verified credit-restriction/throttling notice from the configured
     reviewer explains why no pass ran. Security-sensitive deferrals follow
     `.github/SECURITY.md` private disclosure and escalate to a human rather
     than filing public issues.
  3. **Safety and forge guards:** no `BLOCKED` forge state (such as
     `CODEOWNERS` or a required `ai-review` check held pending/failing by
     throttling), no modifications to `.inspan.json` or `.t3-workflow.json`,
     no open human change requests, no unapproved review-loop disputes, and
     no explicit `Door: one-way` irreversible change.
- **Fail-closed outcomes.** `inspan-merger` produces one of three outcomes:
  `PASS` (record a concise audit note - via `wf.send` when linked, or in the
  thread on a root ticket - and call `wf.merge`), `RETURN TO WORKER` (reply
  to the worker with the exact actionable gap), or `ESCALATE TO HUMAN` (open
  the standard `gate: "merge"` board card, or show the action line directly
  on a root ticket, naming the exact reason). Agents never self-bypass a
  repository's required `ai-review` check.
- **Worker alignment (`skills/inspan-worker/procedure.md`).** Workers may
  address non-security Critical/Major bot-review findings either by fixing
  them in code or by filing a tracked follow-up issue and linking it in the
  resolved thread (routing security deferrals through `.github/SECURITY.md`
  and a `review` gate). When the configured reviewer hits credit limits or
  throttling on a repository whose base branch requires `ai-review`, the
  worker escalates directly via a `review` gate (which inspan relays to the
  board) rather than stalling in `wf.pr ready`.

### Consequences

- Good: repositories opt in cleanly through `.inspan.json` using the existing
  `delivery.steps` schema (`gate: "never"` on `merge`), with zero change to
  repositories that keep `gate: "always"`.
- Good: sensitive paths protected by `CODEOWNERS`, external/fork PRs, one-way
  doors, and credit-blocked required checks continue to surface as normal
  board merge cards for human decision.
- Good: every autonomous merge leaves an explicit audit note naming the
  `review-loop` pass, AI-reviewer pass (or verified throttle), and finding
  dispositions.
- Bad: autonomous merges take one ticket turn to run `inspan-merger` instead
  of executing purely in Rust, because judging finding dispositions and
  throttling comments requires reading review threads.
- Neutral: `inspan skills install` and `inspan skills update` now ship seven
  bundled skills instead of six.

## Pros and cons of the options

### Option 1: Native `gate: "never"` routing + bundled `inspan-merger` skill

- Good: keeps `delivery.steps` uniform, reuses `wf.merge` and reconcile's
  merge wait, and isolates merge-policy checks in one auditable skill.
- Bad: adds a bundled skill and one ticket turn per autonomous merge.

### Option 2: Auto-merge directly in Rust without a ticket turn

- Good: zero ticket turns on ready PRs.
- Bad: cannot reliably judge whether Critical/High AI-review threads were
  addressed by a fix or filed issue, nor distinguish credit/throttling notices
  across CodeRabbit and HeyDeer without brittle regex heuristics in the daemon.

### Option 3: Custom non-builtin delivery skill without changing `src/wf_pr.rs`

- Good: no Rust change.
- Bad: drops `kind: "builtin"` `merge` semantics, breaks `inspan-ticket`'s
  assumption that a missing builtin `merge` means an external merge, and
  leaves `gate: "never"` on builtin `merge` silently broken.
