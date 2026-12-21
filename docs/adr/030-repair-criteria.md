# 030 · Bind repair criteria to saved observations

**Proposed** · Extends [ADR 023](023-functional.md) and [ADR 016](016-inspection.md) for [#97](https://github.com/SteoXX/Axiom/issues/97).

## Context

The grouped repair in [M12D.3](../m12d3.md) sent one writer probe, three descriptions and one criterion in the final acceptance section. The probe was a local check chosen for the worker task. Its count did not describe the scope of the repair.

## Decision

Freeze a versioned criterion list with the fixed repair plan. Each item records the defect ID, selected observation, original commit, report and exact regression check. The check links to the original criterion number and the separate assertion in the plan. Reject incomplete, duplicate, inconsistent or oversized selections before a worker can spend a turn. Require the criterion list when the version marker is present.

Compose the worker acceptance section from that list. Keep the executable worker probe separate and preserve the complete registered suite for each integrated candidate. The worker receives an instruction to report one disposition per defect. The adapter compares the final response for the matched turn against the IDs saved with that exact prompt. From the response it records only the dispositions. Missing, invalid or duplicate claims are unverified. Independent verification and review determine whether the candidate met the criteria. A review decision cites the criterion's own regression instead of a wider control.

## Compatibility and verification

Earlier fixed plans and their saved prompts remain readable. A future worker on an earlier plan receives all criteria and original reproduction context. Earlier groups use a numbered list. A single legacy criterion keeps its original unnumbered text. The composer can omit the added disposition instruction for an older prompt at the size limit. If the required context exceeds the worker envelope, stop before dispatch with no partial prompt. Saved review prompts reconcile under their original contract.

The [offline provider fixture](../../crates/providers/src/threads/feature/criteria_tests.rs) captures requests over standard input for groups of one, three and eight, with denial cases and a size boundary for legacy input. The [reported repair tests](../../crates/infrastructure/tests/review_tests/graph/inspection/reported.rs) exercise exact Git candidates and reject substituted check evidence. The SQLite schema is unchanged.
