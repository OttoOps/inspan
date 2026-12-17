---
status: accepted
date: 2026-12-17
---

# Pick one board decision provider, with no hosted fallback

## Context

[#1279](https://github.com/OttoOps/inspan/issues/1279) asks for a local
alternative to TypeSafe's hosted Jev model for the board's bounded questions,
for users who can't send work to a hosted classifier. The board features that
will ask these questions (#1218 to #1222) should work with either model. Today
`typesafe.enabled` is the only switch, and it means both "inspan may call
TypeSafe" and "the board may decide with TypeSafe".
[ADR 0068](0068-keep-the-typesafe-key-in-a-reference-and-pin-its-hosts.md),
[ADR 0070](0070-keep-the-managed-typesafe-key-beside-the-config.md) and
[ADR 0072](0072-give-execute-typesafe-only-behind-its-own-opt-in.md) set how
the TypeSafe key is kept, where requests may go, and when agents may call
TypeSafe.

A user who picks a local model has chosen not to send the content to a
hosted service. A local model can fail: not installed, still starting, busy,
timed out, or unsure of its answer.

## Considered options

1. A provider setting, `decisions.provider`, with the values `off`,
   `typesafe` and `unridden`, and one decision interface for the shared text
   questions (Choice, Noul and Score). Each provider fails on its own terms.
2. Keep `typesafe.enabled` and add `unridden.enabled`, using whichever is on.
3. A provider setting with an ordered fallback list, such as Unridden first
   and TypeSafe when Unridden fails.

## Decision

Chosen option 1.

- **One provider at a time.** `decisions.provider` picks the model for board
  decisions. A board feature asks through the decision interface and never
  names a provider.
- **Upgrades keep their behavior.** With `decisions.provider` unset, the
  provider is `typesafe` while `typesafe.enabled` is `true`, and `off`
  otherwise. A fresh install is `off` and makes no requests or downloads.
- **No hosted fallback.** A failed or uncertain local decision reports its
  failure to the feature, which falls back to its own rules or asks the
  user. It is never retried with TypeSafe.
- **The local path never touches the key.** The Unridden provider holds no
  TypeSafe config, so a local decision can't read or send the TypeSafe key.
  It doesn't need `typesafe.sandbox`, which still gates only agents'
  `typesafe.ask`.
- **TypeSafe's rules stay.** ADRs 0068, 0070 and 0072 still govern the
  TypeSafe provider, the key and `typesafe.ask`. `typesafe.enabled` still
  gates every TypeSafe call, so `decisions.provider: "typesafe"` with
  TypeSafe disabled reports `disabled`. `typesafe.ask` stays TypeSafe
  whatever provider is chosen.
- **Keys name the answerer.** Each decision carries a key of provider, model,
  weights and rubric version, and the usage record keeps the weights and
  rubric. Both Unridden models report the same model ID, so the weights tell
  them apart. A cache keyed this way doesn't return one model's or one
  rubric's answer for another.

Option 2 lets two switches be on at once, with no rule for which one
answers.
Option 3 would send content to a hosted service after the user chose a local
model to avoid that.

## Consequences

A board feature handles `off` and `unavailable` as well as TypeSafe's errors,
and needs a non-model path for each. A user who wants hosted decisions but no
agent access sets `decisions.provider` to `typesafe` and leaves
`typesafe.sandbox` off. A future mode that tries two models in turn needs its
own ADR, and that ADR must keep this one's no-hosted-fallback rule for a user
who chose a local model. Until Unridden's install and runtime ship, the
`unridden` provider reports `unavailable` for every decision.
