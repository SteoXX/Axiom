# 016 · Review one immutable revision vector

**Proposed** · Extends [ADR 014](014-integration.md) and [ADR 015](015-quality.md). Supersedes no earlier decision.

## Context

A branch result can precede a sibling change to the same repository. The last completed task may see only a subset of the integrated repositories. A reviewer can lose its receipt, dispute a requirement or report the same problem on several commits.

## Decision

Rebuild the packet from the pinned local graph, original approval, recorded writer contributions and detached checks. Compose every writer. Compare each check's complete input vector with the relevant slice of the final vector. Queue missing checks as deterministic verifier tasks. Revalidate before spending a turn and when accepting its result.

Version 15 stores [separate review events and schedule extensions](../../crates/infrastructure/migrations/0015_inspection.sql). Each launch reserves one slot through the same admission transaction as other starts. Use a fresh T3 thread in the planning project, an exact operation title and one bounded prompt. Inspect the original turn on interruption. A missing or ambiguous receipt retains the reservation. Terminal failure, invalid answers and stale candidates cannot clear delivery.

The [assessment](../../crates/engine/src/inspection/assess.rs) binds a complete set of criterion decisions to successful commands. Require a changed line in the cited file and derive the owner from Git history. Resolve disputes against the same snapshot. A reviewer cannot supply a grant, a command to execute or an attempt count. An unresolved blocker cannot disappear through silence or a severity downgrade.

Atomically reserve a batch, extend the schedule and append the transition. Derive corrective scopes, capabilities, resources and checks from the approved owner. Reuse committed inputs and scoped evidence in a new worker. Preserve every prior attempt. Recover extensions by projection over the original approval. Rerun the affected checks before the next independent review. An unsuccessful repair keeps its branch and the charged attempt. A failed or interrupted action never authorizes an unattended retry.

A disputed observation never postpones the stop for a confirmed problem. Lowering a ceiling withdraws queued prompts for affected owners. Unrelated owners keep their grants and the checks required by their remaining changes. If one prompt covers both a stopped and an eligible finding, withdraw the entire prompt to keep the stopped instructions out of the worker. Started operations remain inspectable.

When a correction restores the tree of one repository to its original base, retain the actual commit history and verification vector. Require a matching check to resolve an earlier finding there. Another repository must still have a patch for a new review.

A launch that is provably unsent releases its slot and permits a fresh explicit request on the same candidate. Retain the original prior evidence. Never retry an ambiguous launch this way. An answered stop for one owner cannot suppress a later stop for another owner.

A shared budget key may have several distinct blocking citations. The reviewer must repeat each surviving reproduction and account for each fixed one with distinct repair lines separated by newlines in the resolution. Identical citations count once. Older grouped receipts conservatively treat every cited line as blocking. Removing one addition cannot resolve another. An entire file restored to its base requires a matching check on the current vector.

If a single changed line fixes one reproduction and still contains another on the same key, count it only as a repeat. Require the previous single citation to have left the patch and verify the replacement against both patches. Preserve the higher severity and the attempts already charged. A shared citation cannot resolve multiple blockers.

An explicit inspection can recover this partial result from an older failed review with one prior blocker. Recheck the original binding, immutable prompt, route, independence, schedule and candidate. Only the same confirmed blocker with the overlapping citation can be recovered. A clean answer cannot replace a failure. Keep the original event and routing outcome. Inspection never dispatches a turn or starts a repair.

Keep informational cosmetic suggestions separate from confirmed findings, disputes and other advice on the same budget key. A stopped optional fix remains stopped across reviews and restarts. Store its attempt ceiling in the optional `optional_limits` map in the review event. Older snapshots deserialize with an empty map. If the key later becomes a confirmed blocker, use its saved ceiling or, for older snapshots, the number already spent. Group newly promoted problems by original ceiling and usage in the review transaction. Keep pending or answered decisions intact. This grants no new attempt. The additive payload needs no table migration.

## Consequences

Packets exceeding 16 KiB fail before launch. The profile stores private diffs and structured evidence. A reviewer's instruction to avoid tools does not provide an operating-system sandbox. Findings in one file with the same category and criterion share a repair unit. A rename or reclassification needs operator attention if it obscures the original defect. The scheduler supports up to 512 total tasks including deterministic extensions. Reaching that structural limit rejects the batch without committing a charge.

## Verification

Run the [review workflow tests](../../crates/infrastructure/tests/review_tests/graph/inspection.rs) and [multi-writer replay](../../crates/infrastructure/tests/review_tests/graph/inspection/pinned.rs). They exercise actual local Git and SQLite with scripted thread responses. Use the existing M6 qualification allowance for the real adapter.
