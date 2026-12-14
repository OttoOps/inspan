---
status: accepted
date: 2026-12-14
---

# Plan a whole panel before recording any pick

## Context and problem statement

`wf.pick` returns one pick, and a `models.reviewer` list binds only the
entry the slot chose. A skill that runs a blind panel of judges needs N
seats on distinct models, across at least a minimum number of model
families. Calling `wf.pick` N times cannot promise that: each call records
its pick and debits its pool's credits before the next one runs, so a panel
that turns out short on the third call leaves two orphaned picks behind,
and another launch can take a member between two calls. Skills worked
around this by reading every list entry and pool member read-only first and
hardcoding which models to ask for (issue #1100).

## Decision drivers

- A panel either gets every seat or records nothing: no orphaned pick and
  no pool credit debited for a panel that is refused.
- Reuse the single-pick rules (member states, reserves, limits, strategies,
  model families) rather than a second copy of them.
- A refusal names what is short, so the caller can change the request or
  the config.
- Leave room for repo-declared roles (#1096) without designing them now.

## Considered options

1. `wf.pickPanel` plans every seat under the pool lock, then records every
   pool seat's pick in one store transaction.
2. Record picks one by one and roll back the earlier ones when a later seat
   fails.
3. A read-only `wf.panelPlan` that callers follow with N `wf.pick` calls.

## Decision outcome

Chosen: option 1.

- **One lock, one transaction.** The service takes the pool lock once,
  reads limits, usage and every pool's credits, and plans all the seats.
  Only when the plan meets `seats` and `minFamilies` does it record the
  pool seats' picks, with their credit debits, through
  `Store::pick_add_all`, a single SQLite transaction. A refusal returns
  before any write. Rollback (option 2) would let a crash between the
  writes and the rollback leave picks behind, and a plan the caller follows
  (option 3) can go stale between the plan and the picks.
- **The pool's own strategy picks within a model.** For each pool entry the
  planner calls `pools::choose` repeatedly, dropping the members of each
  model it returns, which lists the models the pool can run now in the
  pool's order of preference with the same skips `wf.pick` makes. Each seat
  is then picked by `choose` among that model's members, so weights,
  reserves and last-resort picks hold within the seat.
- **Family floor first.** Seats go to the earliest candidate of each new
  family until `minFamilies` families are seated, then to the earliest
  remaining models. This meets the floor whenever the candidates can, and
  otherwise keeps list order. A model whose id names no family fills a
  seat but counts toward no family, because two unknown models may be the
  same family.
- **A model spec is a pool of one model.** A `{ model }` entry becomes an
  unconfigured `priority` pool of the instances that offer the model, so it
  gets the same skips (disabled, constrained, limited, reserves), puts an
  instance the spec's `provider` names exactly ahead of the others, and
  records a pick with no credit debit under the blank pool name. Config
  rejects a blank pool name, so no configured pool's move policy or history
  can claim it. Every seat can then be reported with `wf.picked`, and no
  limit move is offered for a model seat.
- **Ready before reserve.** Dropping each discovered model can leave a
  member a reserve holds as the last one, which `choose` then takes as a
  last resort. Models found that way rank after every other model, so a
  ready instance of the same model in a later entry wins.
- **The role seam.** `role` resolves through `role_entries`, which today
  accepts the built-in `ticket`, `worker` and `reviewer` slots and refuses
  any other name. Repo-declared roles (#1096) extend that function.

### Consequences

- Good: a panel is all or nothing, and concurrent single picks cannot
  interleave with it, since both take the same lock.
- Good: every seat carries a pick the caller reports with `wf.picked`, so
  `inspan doctor --repair` treats it like any other pick, and a pool seat
  also gets limit moves.
- Bad: a seat's credit is debited only among the members of its model, so
  in a mixed pool a panel balances load across instances of one model, not
  across the pool's models.
- Bad: the planner holds the pool lock while it plans N seats, a little
  longer than a single pick holds it.
