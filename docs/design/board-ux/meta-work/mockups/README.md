# Iteration 1 board mockups and blind evaluation

Self-contained, strict-CSP HTML/CSS mockups for Iteration 1 of epic
[#380](https://github.com/OttoOps/t3-codemode/issues/380) (sub-issue
[#384](https://github.com/OttoOps/t3-codemode/issues/384)), rendered over the
Phase 2 deterministic multi-initiative fixture (`current/state.json` and
`current/flow.json`) and evaluated against the [#383](https://github.com/OttoOps/t3-codemode/issues/383)
rubric, automated gates, Layer 1 blind cold-reader probes and Layer 2 blind
comparative judging.

See [`../iteration-1-design.md`](../iteration-1-design.md) for the complete
view specification, API contracts and trade-off summary.

## Files

| Path | Purpose |
| --- | --- |
| [`build_mockup.py`](build_mockup.py) | Reads `../current/{state,flow}.json`, computes the Iteration 1 additive projection (initiative rollups, truthful run counts, transitive bottleneck holds, derived stall health and reconciled slot allocation) and generates `board.html`. |
| [`board.html`](board.html) | Self-contained interactive Iteration 1 mockup (`default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'`, zero external runtime dependencies). Supports `?layout=dispatch\|workspace`, `?theme=dark\|light`, `?view=dispatch\|issues\|queue\|activity`, `?groupby=initiative\|state\|repo`, `?expand=all`, `?focus=<init>`, `?ticket=<label>`, `?graph=grouped\|expanded`, `?cp=1`, `?ptab=<tab>`. |
| [`capture.js`](capture.js) | Headless Playwright capture script for all 36 core stills (`2` layouts x `3` views x `3` widths `1440x900`, `1280x800`, `390x844` x `2` themes `dark`, `light`) plus 10 interactive probe stills (`expanded`, `focus-sync`, `drawer-103`, `graph-trace`, `phone-issues` per layout) and live DOM/contrast/CSP measurements. |
| [`audit_gates.py`](audit_gates.py) | Audits all 12 new Automated Gates (`C1`-`C5`, `M1`-`M4`, `Z1`-`Z3`) plus `U1`, `N1`, `G11` (WCAG AA contrast) and strict CSP compliance, and emits `captures/gates.json`, `captures/metrics.json` and `captures/bundle.json` for `calibration/build_packets.py`. |
| [`run.sh`](run.sh) | Reproduces `board.html`, serves it on an isolated local port (`47797` by default, never touching any running `t3cm` service) with production CSP headers, captures all 46 WebP stills and runs `audit_gates.py`. |
| [`captures/`](captures/) | Committed WebP stills (`1440x900`, `1280x800`, `390x844` in dark and light + interactive probes), `gates.json`, `metrics.json`, `report.json` and `bundle.json`. |
| [`evaluation/`](evaluation/README.md) | Committed final blind evaluation artifacts (`key.json`, `manifest.json`, `layer1-*.json`, `layer2-*.json`, `summary.json`) comparing the Iteration 1 mockups head-to-head against the same-round v0.18.0 baseline and the 11 Phase 1 cohort anchors. Both layouts pass Conditions 1-4 (`OVERALL=PASS`). |

## How to reproduce

Rebuild the mockup, capture all stills and verify all 12 Automated Gates:

```sh
bash docs/design/board-ux/meta-work/mockups/run.sh
```

To inspect interactively in a local browser without running Playwright, serve
the directory over HTTP or open `docs/design/board-ux/meta-work/mockups/board.html`
directly (`?layout=dispatch&theme=light`, `?layout=workspace&theme=dark`, etc.).

To rebuild the exact blinded evaluation packets used for the committed blind
evaluation (stored outside git to avoid duplicating PNGs):

```sh
python3 docs/design/board-ux/meta-work/calibration/build_packets.py \
  docs/design/board-ux/meta-work /tmp/meta-work-iter1-replay \
  --candidate-dir docs/design/board-ux/meta-work/mockups/captures \
  --candidate-label iter1 \
  --key docs/design/board-ux/meta-work/mockups/evaluation/key.json
```

To re-score the committed blind evaluation replies:

```sh
python3 docs/design/board-ux/meta-work/calibration/score_calibration.py \
  docs/design/board-ux/meta-work/mockups/evaluation
```

## Automated gate verification summary

| Check | Dispatch mockup | Workspace mockup |
| --- | --- | --- |
| Automated Gates (`C1`-`C5`, `M1`-`M4`, `Z1`-`Z3`) | `12 / 12` pass | `12 / 12` pass |
| `U1` Desktop zero page scroll (`1440x900`, `1280x800`) | Pass | Pass |
| `N1` Zero gradients or box-shadows on panels/cards | Pass (`0`, `0`) | Pass (`0`, `0`) |
| `G11` Minimum WCAG AA text contrast (`>= 4.5:1`) | Pass (`5.19` light / `5.54` dark) | Pass (`5.19` light / `5.54` dark) |
| Strict CSP (`default-src 'none'`, `0` console errors, `0` external requests) | Pass | Pass |
| All 6 ticket groups visible on `1440x900` landing | `6 / 6` | `6 / 6` |
| All 4 `Needs you` cards visible on `390x844` phone landing | `4 / 4` | `4 / 4` |
