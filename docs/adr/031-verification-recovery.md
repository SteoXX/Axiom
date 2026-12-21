# 031 · Continue a failed fixed repair on its retained candidate

**Proposed** · Extends [ADR 015](015-quality.md), [ADR 023](023-functional.md), [ADR 028](028-feature-automation.md) and [ADR 030](030-repair-criteria.md) for [#98](https://github.com/SteoXX/Axiom/issues/98). Earlier grants keep their original meaning.

## Context

[M12D.3](../m12d3.md) had a completed writer, a useful Git tip and a failed integrated verifier. A new execution of the same assertions on the same files could not correct the code. Recreating the project would separate the repair history and its limits.

## Decision

Limit automatic recovery to a fixed local repair with one scoped writer and a terminal read-only verifier, before independent review. Other graphs have no uniquely determined writer or verified set of prerequisites. M6 continues to own review findings. There is no new provider route, check selection, publication or merge authority.

IPC version 11 distinguishes an extended promotion with its displayed settings from a one-shot promotion. A separate contextual decision identifies the original run, schedule sequence and failed operation. [Schema 28](../../crates/infrastructure/migrations/0028_verification.sql) links either grant to the existing process owner, optionally naming that failed operation. No grant is backfilled. The live owner and the durable grant must agree. Restart, loss of ownership, revocation or applicable policy changes end progression. After staging each new intent under the SQLite write lock, the engine admits that one effect at the final owner check synchronized with retirement. Loss before admission rolls back the intent. No effect begins without a committed intent. Later retirement blocks the next effect. An admitted operation can still be inspected. Resuming a queue cannot restore its permission.

For a settled verification record, retain every independent result, including mismatches with a zero exit status. Continue checking in the same copy only while the result is known and the checkout is current. Use the [deterministic classifier](../../crates/engine/src/verification.rs). A confirmed assertion mismatch, structured journey discrepancy or recognized code failure may justify a correction. A previously passing command that now exposes a defect identifies a regression. A missing exit, changed copy, invalid marker, uncertain outcome, environment failure or mixed transient result cannot authorize a writer. A purely temporary exit of 75 permits an explicit retry of the original verifier within its task limit. A pending check is never replayed on startup.

Verify the original Git inputs outside the transaction. Compare the schedule, plan and receipt again under the write lock. In one transaction reserve one shared cycle and one attempt per failing problem, validate the full corrective request, append the correction and verifier, and record attribution. The selected defect ID is stable across revisions. Other commands use repository and position in the frozen registration. Retain the failed leaf as superseded history. It proves no dependency and contributes no passing checks. Its successful prerequisites seed the next writer. Reuse the approved owner, resource requirements, read and write scopes, registered commands and original criteria. A subsequent passing suite still needs an independent review of the resulting vector.

## Consequences and verification

The grant ends with independent assessment, including any unresolved review findings. Historical check successes inform the correction and never exempt the new tip from verification. Review and verification corrections share a cycle ceiling. A repeated failure keeps its attempts even when an intervening batch addresses another problem. No operator response replenishes a limit. A prompt that cannot fit stops before dispatch. Scope changes, new checks and new diagnoses outside this fixed graph require separate human evaluation.

The [journal fixtures](../../crates/infrastructure/tests/review_tests/graph/inspection/reported/promotion/recovery.rs) exercise correction races, exact candidate ancestry, broader controls, budget denial, revocation, stale Git tips and a lost verification receipt. The [background tests](../../crates/background/tests/reattach/automation.rs) detach the client and lose a simulated corrective launch acknowledgement. These tests use real local repositories and synthetic provider replies.
