# Component upgrade checks

Run in a disposable Linux x86-64 VM with a user systemd manager, glibc 2.39,
OpenMP, git, curl, Python 3.12 and 20 GiB of free space. The tests use isolated
homes, including a separate model directory. Keep the assets outside the checkout.
From this directory, set `assets` to a scratch directory and `candidate` to an
absolute path to the Inspan release build with the board embedded.

```sh
./fetch-assets "$assets"
./verify-components --assets "$assets" --releases releases.tsv --subject baseline --expect-repair-gap
./verify-components --assets "$assets" --releases releases.tsv --subject candidate --candidate "$candidate" --require-zero-manual-sync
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
