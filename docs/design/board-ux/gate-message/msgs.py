import json, sys
LINE = '**ACTION NEEDED:** reply "open the PR" to open it with the last review fix unverified by the reviewer, or "review again" for one more gpt-6.2-sol round, here: https://github.com/OttoOps/inspan/compare/main...ci/494-mutants-grading-tests'
PROSE = LINE + """

#494 PR 2/5 review-loop with gpt-6.2-sol on high ran 3 rounds + 2 extension rounds (budget spent). Fixed and resolved: S1 completion marker (also for zero-mutant shards), S2 fork docs, S4 unreadable outcomes.json skipped, S5 partial notice in summary.md.

Open: S3, a race between an aborted shard's artifact upload and leftover writers.
- Reviewer (round 5): after an OOM kill of cargo-mutants, nextest can keep appending to mutants.out/log/<scenario>.log, because cargo-mutants hands it the file directly, so the upload can race it.
- Me: agreed, and fixed after the budget ended. The scope is now named mutants-$SHARD and the step runs `sudo systemctl stop mutants-$SHARD.scope` after cargo-mutants returns, which kills and waits out leftovers (tested locally on systemd 255). RuntimeMaxSec=105min stops the scope before the 110-minute step timeout. Only aborted shards are affected, and those are already reported as partial.

Final workflow verified on Actions: run 47224938802 graded inspan#487's diff, 24 caught / 3 missed (pr_chaos: 1 / 26), all shards complete. Acceptance run 47210378704 on inspan#462: 68 caught / 12 missed / 20 unviable (pr_chaos: 2 / 78 / 20)."""
TEMPLATE = LINE + """
**Decide:** Open the PR now, or run one more review round?
- "open the PR": the S3 fix ships without a reviewer re-check
- "review again": one more gpt-6.2-sol round on the S3 fix

### At a glance
- **Review:** 5 rounds, gpt-6.2-sol on high, budget spent
- **Findings:** 4 resolved, 1 open (fixed, not re-reviewed)
- **Actions:** 2 runs green, all shards complete

### Open (1)
- **S3** Aborted shard's upload races leftover writers
  - **Reviewer:** after an OOM kill, nextest keeps appending to `mutants.out/log/<scenario>.log`
  - **Fix:** stop the `mutants-$SHARD` scope after cargo-mutants returns
  - **Timeout:** `RuntimeMaxSec=105min` lands before the 110-minute step limit
  - **Blast radius:** aborted shards only, already reported partial
  - **Tested:** locally, systemd 255

### Resolved (4)
- [x] S1 completion marker, also for zero-mutant shards
- [x] S2 fork docs
- [x] S4 unreadable `outcomes.json` skipped
- [x] S5 partial notice in `summary.md`

### Evidence
| Graded | Run | Caught | Missed | Unviable | pr_chaos |
| --- | --- | --- | --- | --- | --- |
| inspan#487 diff | 47224938802 | 24 | 3 | - | 1 / 26 |
| inspan#462 acceptance | 47210378704 | 68 | 12 | 20 | 2 / 78 / 20 |"""
src, out = sys.argv[1], sys.argv[2]
s = json.load(open(src))
c = s["cards"][0]
c.update(label="inspan#494: mutation grading that finishes", text=LINE, options=["open the PR", "review again"])
json.dump(s, open(out + "/state.json", "w"))
json.dump({"prose": PROSE, "template": TEMPLATE}, open(out + "/msgs.json", "w"))
