# Component upgrade checks

Run in a disposable Linux x86-64 VM with a user systemd manager, glibc 2.39,
OpenMP, git, curl, Python 3.12 and 20 GiB of free space. The tests use isolated
homes, including a separate model directory. Keep the assets outside the checkout.
From this directory, set `assets` to a scratch directory and `candidate` to an
absolute path to the Inspan release build with the board embedded. Set `commit`
to its full git revision as supplied by the caller. The VM needs passwordless sudo for systemd to confine
the unprivileged candidate processes to loopback.

```sh
./fetch-assets "$assets"
./verify-components --assets "$assets" --releases releases.tsv --subject baseline --expect-repair-gap
./verify-components --assets "$assets" --releases releases.tsv --subject candidate --candidate "$candidate" --commit "$commit" --prepared-transition
```

The baseline uses published Inspan 0.116.0 and 0.117.0. The Git repository
rename changed the archive prefix. Recreate the original worker source archive
from its exact commit and verify all inputs against the recorded SHA-256
digests. Never count a failed install or a failed first decision as evidence
of the upgrade problem.

The candidate run exercises the target binary's staging entry point and
starts that binary on the old installation. It must serve a local decision
with the 0.6.1 worker and the same Gemma weights without an install request
after cutover. The test checks file identity, modification time and digest.

The snapshot covers 20 consecutive stable GitHub releases published through
2026-12-22 21:42 UTC. Every row advances one release feed while the others
stay put. The service must report all three real version numbers during each
check. A newer Sidepull release stays informational until Inspan approves it.
A missing or failed check cannot imply that the component is current. Read
operations must leave Drawbar unchanged. Release discovery replay does not
prove live upgrade, recovery or one-hour delivery. Track those separately.

## Frozen expectations

- Require a successful decision with 0.5.0, the missing-runtime error under
  0.117.0, then a successful decision after the original repair. Check the
  Gemma file's inode, modification time and SHA-256. The new path stages under
  load without external network access and must leave the install record
  untouched. Restart the old host and ask again before starting the candidate.
- Start the replay at Inspan 0.130.1, Sidepull 0.8.0 and Drawbar 0.34.3.
  Every historical Inspan event is current on this candidate. A separate
  99.1.0 event needs an offer or a named blocker for unmanaged hosts. Every Sidepull event is paired. Drawbar
  through 0.36.2 is current and 0.36.3 requires an offer or named blocker.
  An outage must preserve the last success time. Compare installation files
  and links before and after checking. Do not change this fixture to follow a
  new pin. Add another one.
- Keep Sidepull 0.6.1 in the first host with staging. Test a subsequent pin
  change via the actual updater with a local release feed. Require an answer
  before declaring success, no repair and unchanged weights. Inject a worker
  that starts but fails its decision. The previous pair must answer again.
- Reject a substituted 0.10.2 worker under the 0.6.1 host before inference.
  For Glimmer, fix the model, device, quantization and batch. Freeze twice
  the maximum observed repeat noise on the approved pair as the label score
  tolerance before running the candidate. Require exact prompt hashes and
  choices unless a reviewer approves a new profile.
- Replay 0.7.0 through 0.10.2 for pin proposals. Check 0.7.0, 0.8.0, 0.9.0,
  0.10.0 and 0.10.2 for linked changes and 0.9.1 for Python retirement.
  Skip 0.9.2, 0.9.3 and 0.10.1 only with evidence. Require reviewed profile
  changes from 0.10.0. Require one proposal for the newest relevant candidate,
  both lockfiles and verified pins. No self-approval or blanket refusal.
- Drawbar must preview the changes it makes. A changed link, stale approval,
  or a bare board request alone changes nothing. Require provenance for
  automatic changes, report installed version separately from health and
  check uninstall restoration. Use an older CLI without strict verification
  and JSON as the negative control.
- Compare load with and without a swap using continuous decisions, a 90-second
  tool call, Git activity in 20 worktrees, a lane build and a held lease.
  Require unchanged ownership, no extra failed operations, and one swap for
  two tabs and a competing CLI. Do not substitute a different release after
  confirmation. The pause limit is 60 seconds or twice the measured cold
  start, whichever is longer.
- Interrupt download, staging, swap, restart and cleanup. Reboot after swap.
  Within the pause limit plus 60 seconds, one complete pair must answer
  without intervention. Compare disk, running processes, record and Settings.
  Retry and exercise recovery with each project's shim unavailable in turn.
- From the freeze time, observe the next 20 consecutive stable releases.
  Record release discovery or a check failure within one hour on enabled,
  connected hosts. Track time to eligibility and successful install separately.
  Continue until one actual pin change and one Drawbar update finish.
  Unobserved cases stay unverified.
