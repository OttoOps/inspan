# Gate bodies

A gate or blocker body is read on the board's **Full message** dialog, in a
few seconds, before the user answers. Write it as a cheat sheet: the
decision first, then the state at a glance, then the detail behind it. The
board draws each part below as its own block, so a body in this shape scans
in one look while keeping every fact.

## Shape

Write the parts in this order and leave out any part with nothing to say:

1. **Action line**, as [SKILL.md](SKILL.md#action-lines) defines it. The
   board shows it as the ask and drops it from the details. A blocker
   passes it as `ask` instead, one question with the choices named, and
   its answers as `options`. inspan writes the action line, and the ask
   is already the question, so a blocker's body starts at part 3, with one
   bullet per option.
2. **Decide line**: `**Decide:** <the question, in plain words>?`
3. **Answers**: one bullet per quoted answer on the action line,
   `- "<answer>": <what that answer does>`, the answer spelled as on its
   button. Full message shows each line beside its button, and a cut-short
   button also shows it on hover, on keyboard focus and when tapped.
4. `### At a glance`: two to four `- **Label:** value` bullets with the
   counts and verdicts (rounds run, findings resolved and open, checks).
   When a review ran past its configured rounds, its line names the
   extension and the reason the review's report gives for it:
   `5 rounds (3 + 2 extension: state/concurrency finding S3 open)`.
5. `### Open (n)`: one bullet per unresolved item, `- **<id>** <title>`,
   with indented `- **Label:** value` bullets under it for its facts
   (`Reviewer`, `Fix`, `Blast radius`, `Tested`).
6. `### Resolved (n)`: one `- [x] <id> <title>` bullet per item.
7. `### Evidence`: a table of runs, counts, or links, with numbers in their
   own columns.

## Rules

- One idea per bullet, at most 15 words. Prose paragraphs belong in the
  thread, not the gate.
- Keep each answer to 1-3 words, 24 characters at most: the button shows
  the label, and a longer one is cut short on a narrow card. The
  explanation goes in the answer's `- "<answer>": <consequence>` line, not
  in the label. Write `"rework"` with the line
  `- "rework": make the task files an input instead`, not the whole
  sentence as the answer. `wf.send` returns a `warning` naming any answer
  over 24 characters. Delivery answers inspan matches word for word, such
  as `"merge and deploy"`, `"merge, deploy and publish"` or `"skip <id>"`,
  keep their wording. On a `merge` or `delivery:<id>` gate, any answer in
  that shape (stage ids joined by commas and "and", or `skip` and one id)
  gets no warning, whether or not the stages are configured.
- Each answer's line says its consequence, including what it skips or
  risks ("the S3 fix ships without a reviewer re-check").
- Put two facts that compete for attention on separate labelled lines
  rather than in one sentence.
- Labels are plain nouns. Identifiers, paths and commands go in backticks.
- A decision about a pull request, open or merged (a review finding, a
  merge, a `pr`-scoped delivery stage), names it so the board shows it on
  the card: its URL after `here:`, or a `[[pr:<owner>/<repo>#<n>]]` token
  when `here:` holds another link.

## Example

```markdown
**ACTION NEEDED:** reply "open the PR" to open it with the S3 fix unverified, or "review again" for one more gpt-6.2-sol round, here: https://github.com/acme/widgets/compare/main...ci/494-grading
**Decide:** Open the PR now, or run one more review round?
- "open the PR": the S3 fix ships without a reviewer re-check
- "review again": one more gpt-6.2-sol round on the S3 fix

### At a glance
- **Review:** 5 rounds (3 + 2 extension: state/concurrency finding S3 open), gpt-6.2-sol on high, budget spent
- **Findings:** 4 resolved, 1 open (fixed, not re-reviewed)
- **Actions:** 2 runs green, all shards complete

### Open (1)
- **S3** Aborted shard's upload races leftover writers
  - **Reviewer:** after an OOM kill, nextest keeps appending to the log
  - **Fix:** stop the `mutants-$SHARD` scope after cargo-mutants returns
  - **Blast radius:** aborted shards only, already reported partial
  - **Tested:** locally, systemd 255

### Resolved (4)
- [x] S1 completion marker, also for zero-mutant shards
- [x] S2 fork docs
- [x] S4 unreadable `outcomes.json` skipped
- [x] S5 partial notice in `summary.md`

### Evidence
| Graded | Run | Caught | Missed | Unviable |
| --- | --- | --- | --- | --- |
| widgets#487 diff | 47224938802 | 24 | 3 | - |
| widgets#462 acceptance | 47210378704 | 68 | 12 | 20 |
```
