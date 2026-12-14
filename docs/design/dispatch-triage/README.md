# Dispatch review prototype

[Design epic #991](https://github.com/OttoOps/inspan/issues/991) asks how quickly an operator can identify a decision, its target and any stalled work.

Open [index.html](index.html) directly in a browser. From GitHub, use **Download raw file** and open the downloaded HTML. The file works offline with fictional data. All replies stay in memory. Reset, a workload change or a page reload clears them.

## Try the two views

1. Start with **Demo · 2 asks**. Identify the repository receiving the merge and the issue that would remain open after closing a duplicate. Read both choices without hovering. Inspect an initiative that has gone silent.
2. Choose **Demo · 6 asks**, then **Triage all 6**. The overview limits the queue to two tiles. In focused triage, select another item, type a custom reply and switch away and back. Try an answer, then Undo within five seconds. Press Escape to return.
3. Try **Demo · 1 ask** and **Demo · Clear**. Compare the room available for work in progress. Resize to a phone width and check the first decision and the long duplicate option.
4. Open the capacity summary. Check whether the two limits and the running worker count are distinguishable.

The design questions are whether the target and alternatives are clear within three seconds, and whether an operator can find stale work within ten. Measure those separately with a fresh reader. Layout measurements alone cannot establish either result.

## Scope

This study covers decision layout, investigation, overview and focus transitions. The compact header contains demo controls in place of production navigation and composers. Counts, health and work rows are sample snapshots. Simulated answers clear prompts and record local feedback. They do not model actual merge outcomes, remote events, queue scheduling, saved layouts or service recovery. Production behavior and regression tests belong to the epic's sub-issues.

## What shipped

The epic's sub-issues shipped this design into the existing Dispatch panes rather than as a separate page. Needs you tiles name each decision's exact target and show its answers, wrapping a long one; only an answer over five lines is cut short, and only a set taller than four rows of one-line answers, or a short window, puts some behind a `+N` chip. Up next lists the decisions past the first row, and Focus docks the selected decision's details beside the queue. Needs investigation sits at the top of Initiatives, with a mark, a word and a time on each row. [evidence.md](evidence.md) compares the shipped board with these reference views at the same sizes, and records the epic's integrated checks. The [board guide](../../src/board.md) describes the shipped behavior.

## Reference views

These Chromium screenshots come from the local HTML with the default synthetic data at 1280 by 800 and 390 by 844. The focused view uses six asks with the second selected.

![Overview showing a cross-repository merge, duplicate decision, two stalled initiatives and active work](overview.png)

![Focused triage with a queue of six decisions and the duplicate question selected](triage.png)

![Phone layout with the two decisions and all five answers visible](phone.png)
