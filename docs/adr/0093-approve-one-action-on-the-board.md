---
status: accepted
date: 2026-12-20
---

# Approve one action on the board

## Context

[ADR 0055](0055-ignore-the-app-opt-out-in-agent-sessions.md) and
[ADR 0056](0056-stop-agent-gh-where-the-app-cannot-route.md) keep an agent
from silently taking over the owner's GitHub login. [ADR 0060](0060-drop-workflows-write-from-the-agent-app.md)
keeps workflow writes out of the App. A branch workflow can run before
review. Giving the permission back to the App would change the risk on
every push.

A real exception currently requires the owner to leave the board, find
the right worktree and push a branch that may have moved since the request.
An ordinary gate can be answered by another agent. A free-text reply has
no binding to the operation or the revision.

## Considered options

1. Allow an agent to switch identities after a chat reply.
2. Add a general command runner behind an approval button.
3. Collect the request on the board and give each privileged action a
   specific implementation.

## Decision

Choose option 3. Keep the App rules from ADR 0060 and add another way
for the owner to push a workflow change. They may push the reviewed
commit from a paired board browser or use their own terminal as before.

Any T3 thread can post one pending request. A dedicated decision route
checks the board's settings permissions and the current card. Approval
also requires a separate browser session paired by the owner. A normal
board login, a recorded message or a reply button cannot grant permission.

For a process decision, the originating thread can claim the approved
scope once. The scope is guidance for the agent and confers no privileges.
For a GitHub push, the owner's click starts the work in the service. The
thread can read the result. It never receives an account grant.

The service checks the project, the single origin push target, the named
login, the branch and both commit ids. It uses a temporary bare repository
to read the local objects separately from the project's settings and
hooks. It checks ancestry before applying an exact lease on one ref.
Creating a branch requires an absent remote ref. There is no general
credential endpoint or command string in a request.

## Consequences

- An open request survives a restart. A queued wake can be delivered
  later. Decisions and claims use the same SQLite store across processes.
- A push attempt is spent before the first account operation. An
  interrupted attempt becomes unconfirmed after five minutes. Inspect
  the remote before considering another request.
- Pairing for approval is a separate five-minute enrollment with a
  revocable 30-day session. It separates ordinary board access from
  consent. Inspan still trusts the machine and the operating system
  account that controls its files and services.
- Future actions that require a different identity need their own
  typed scope, review and executor. A process exception cannot serve
  that purpose.
