# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Solo and small-team software engineers operating autonomous AI coding agents through Inspan (`inspan`), which supports harnesses such as T3 Code. They check the board throughout the workday on desktop browsers (and occasionally remotely on mobile via Tailscale) for quick 3-to-15-second operational glances between coding sessions, plus occasional triage bursts.

## Product Purpose

The Inspan board is the live operational control panel for autonomous ticket and PR workflows across one or many repositories. It replaces an LLM overseer thread by aggregating every ticket thread, worker thread, PR, human approval gate, newly filed issue, flow run, dependency graph, and activity stream into one local web UI.

Success means an operator glancing at the board can answer both the **3-second tactical interrupt** and the **10-second meta-level portfolio check** without parsing prose, mentally reconstructing hierarchy, or opening GitHub tabs:

**3-second tactical interrupt (always leads):**
1. **What is waiting for me to answer?** (Blockers, gates, merge approvals, launch offers, and pool-limit moves, ranked by downstream impact with exact equal-weight one-click reply options.)

**10-second meta-level and organized operational glance:**
2. **Which initiatives are active, how far along is each, and which are stalled or blocked?** (A landing portfolio rollup across flow runs, epics, tracks, and milestones showing state-split progress, derived health including silent stalls, and honest running vs blocked counts.)
3. **Which single blocker holds up the most downstream work?** (Computed direct and transitive hold counts across repositories and initiatives, paired with the action that clears it and direct trace on the dependency graph.)
4. **Where are ticket slots going, and why is queued work waiting?** (Occupied slots vs cap separated from actively running workers, reconciled per initiative, with waiting work split by cause: person, dependency, or slot cap.)
5. **What issues and PRs are in progress, grouped by the work they advance?** (Contiguous initiative/epic grouping with ADR-0021 epic-watcher containment, nested sub-epic paths, repo-qualified identifiers, non-subtractive group-by controls, and collapsible healthy/idle groups across both Dispatch and Workspace layouts.)

## Positioning

Unlike general issue trackers (Linear, Jira, GitHub Projects) or generic agent logs, the Inspan board couples deterministic workflow orchestration directly to live agent threads and GitHub PR readiness: gates enforce head-SHA merge checks, workers report structured multi-PR chains (`PR 4/10`), flow runs unwind epic and lane DAGs across repositories, and human replies route directly back into the exact waiting agent thread without spending tokens on an overseer LLM.

## Operating Context

- Served locally by the `inspan` Rust daemon (`http://127.0.0.1:47731/`) and optionally remotely over Tailscale Serve HTTPS or pairing cookies.
- Live state flows from `GET /api/state`, `GET /api/flow`, `GET /api/flow/runs`, `GET /api/usage-stats`, `GET /api/msg/{handle}`, and SSE `/api/events`.
- Must work across quiet states (0 decisions waiting, 1-2 active tickets), busy multi-initiative states (4+ repos, 10-14 concurrent tickets near `maxTicketsTotal`, multiple flow runs and epics, nested sub-epics, stalled work, cross-repo blockers, 15+ active PRs, 15+ new issues, 50+ dependency graph nodes), and degraded states (flow off, stale GitHub reads, or Jira/GitLab trackers).
- Desktop-primary at 1280px-1920px+ in both `Dispatch` and `Workspace` layouts, with responsive phone support (390px) providing 1-tap access to interrupts, initiatives, active issues, and PRs.

## Capabilities and Constraints

- Zero external runtime dependencies: a React and TypeScript app built by Vite from `web/` and embedded in the binary, under strict CSP (`default-src 'none'`; `script-src 'self'` and `style-src 'self'` with no inline code; no remote scripts, styles, or fonts).
- Full functional scope of the board: Needs you decision cards (impact-ranked blockers first, equal-weight option buttons, custom reply, 5s undo, dismiss, full-message view), Initiatives portfolio rollup and slot allocation bar, Initiative Focus drill-down and Ticket/PR Inspector drawer, grouped active Issues in progress (with Initiative / State / Repository group-by and ADR-0021 epic containment), initiative-grouped PRs in progress (with repo-qualified parent keys and an Active / Merged / All filter), grouped New issues triage (Launch / Dismiss / Restore), Queue & Graph (collapsed initiative/track summary nodes in view on arrival, critical-path trace, Ready / Blocked / Skipped queue, Flow runs), Activity & Settled stream, Launch tickets and Ask your agent composers, Launch routing and pool health, Contexts and filters, Settings, Dispatch and Workspace layouts with structural parity, light/dark themes, and keyboard navigation (`j`/`k`, `/`, `l`, `a`, `Esc`, `?`).

## Evidence on Hand

- Live board implementation: `web/src/`, `src/board.rs`, `src/flow.rs`, `src/flow_run.rs`, `src/web.rs`, `src/web/app.rs`.
- Full board specification: `docs/src/board.md`, `docs/adr/0020-flow-runs.md`, `docs/adr/0021-epic-tickets-watch-their-run.md`.
- Prior board UX critique and references: `docs/design/board-ux/critique.md`, `docs/design/board-ux/rubric.md`, `docs/design/board-ux/README.md`.
- Multi-initiative meta-work research, anonymized `acme/*` fixture (4 repos, 13/14 slots, 5 initiatives + ad-hoc, 50 graph nodes, cross-repo bottleneck `widgets#103`, stalled epic `gizmo#20`), audit, blind judging baseline, and Iteration 1 design spec: `docs/design/board-ux/meta-work/`.

## Product Principles

1. **Interrupts lead when present, disappear when clear.** Waiting decisions demand immediate 3-second visual dominance when count > 0, never clip open cards at desktop landing, and yield their space to active work when count = 0.
2. **Group by the work, fold the noise.** Organize active tickets and PRs by initiative or epic by default, contain ADR-0021 epic watchers with their children, keep groups with an open decision card expanded, and fold healthy, quiet-idle, and completed groups in `Issues in progress` with counts and member states intact while keeping stalled initiatives visible in the `Initiatives` rollup.
3. **Human titles and repo-qualified keys over opaque identifiers.** Issue numbers and PR numbers are repo-qualified anchors (`widgets#103`) paired with readable titles and state-split progress.
4. **One fact, one place; truthful telemetry everywhere.** Remove duplicate card prompts in ticket rows, repeated group-redundant pills, and misleading slot counts (separate occupied slots from actively running workers, and exclude blocked tickets from `running`).
5. **Semantic zoom with preserved context.** Move from portfolio rollup to initiative detail to ticket, PR, or gate and from collapsed to expanded dependency graph in at most 2 clicks with zero context-dropping view switches, while keeping `Needs you` one click away.
6. **Layout parity without losing calm.** `Dispatch` and `Workspace` share one structural model (grouping, containment, counts, rollups, and bottleneck visibility); `Workspace` compacts secondary chrome while keeping that structure intact.
7. **Secondary controls stay reachable without taxing every glance.** Composers, routing telemetry, filters, and triage queues remain one click or shortcut away without crowding live operational status.

## Accessibility & Inclusion

- AA contrast in both light and dark modes; status conveyed through shape + label + color (never color alone).
- Full keyboard operability with visible focus rings, skip links, semantic landmarks, and reduced-motion respect.
