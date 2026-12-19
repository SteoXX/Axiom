# 026 · Review the complete integrated patch in one indexed T3 turn

**Proposed** · Extends [ADR 016](016-inspection.md) and [ADR 024](024-products.md). Supersedes only their input ceilings for new reviews. Keeps the [recovery rules](019-interruption-recovery.md) and [routing policy](021-routing.md).

## Context

The earlier 16 KiB feature and 32 KiB product packets rejected a 24-file text change. Separately approving each component would lose the interaction between a changed contract and its consumers. Unbounded fan-out would multiply independent launches and consume the repair allowance.

## Decision

Build an [index](../../crates/engine/src/inspection/context.rs) from the exact cumulative Git diff of each repository in the reviewed vector. Partition at file boundaries, retain the original UTF-8 bytes and identify each file by repository, owner, relative path, byte range and hunk count. Order IDs by repository, approved owner and path. Account for each changed path once. Keep mode-only operations and empty-file changes. Accept exact Git mode metadata only within the cited file. A mode line cannot resolve a text defect. A reverted repository retains its commit history and checks even with no remaining files.

Send one complete packet to a fresh T3 reviewer under the frozen route. Include the approved plan, conventions, every criterion, command receipts, prior findings, base commits, revision vector, unchanged Git patch text and the index. Require acknowledgment of every ID once in order and a separate integrated assessment in the same response. Continue to require every criterion decision, passing command, cited defect and explicit resolution. Preserve the existing independent-session and repair checks. The index establishes which bytes were supplied. A reviewer’s acknowledgment records its claim of inspection. Neither establishes the quality of its reasoning.

Bound the full encoded prompt to 128 KiB and its JSON string echo to 256 KiB. The latter reserves at least half the existing 512 KiB thread read for the answer and T3 metadata. Reject a smaller known model allowance using one token per input byte plus 8,192 tokens for the response. This is a conservative local sizing rule. The current CLI supplies no per-model context or cost measurement. Never assume a monetary cost of zero. Reject unsupported content, insufficient coverage, an oversized request or a spent reviewer budget before starting a turn. Keep all unrelated transport limits unchanged.

Persist the index and estimate with the review intent, then the original binding and accepted report in the existing SQLite review journal. Missing context marks an older protocol. Reproduce the original legacy prompt and limits when reconciling its original session. Never replay a start to discover its result. Compare the exact user text echoed by T3 and revalidate the candidate from Git before accepting the report. An interrupted or uncertain observation carries no permission for another turn.

On a fix, rebuild the complete packet and invalidate the previous assessment. Repeat every required check whose input vector changed. A blocker can be cleared only by a fresh reviewed result under the existing rules. Include complete findings and citations in the corrective brief. Size every read-only prerequisite using the canonical worktree root, the fixed-width detached checkout name and the maximum full Git ID width before committing a cycle. Roll back the repair reservation if the worker context cannot carry it.

## Consequences

The private journal stores the exact patches and structured answers. Do not copy these into analytics exports or public reports. One packet bounds cost and keeps the integrated behavior visible to one reviewer. An oversized change remains blocked and needs a smaller independently testable candidate. Binary replacements, submodules and non-UTF-8 patches require manual attention. A failed or truncated provider response cannot authorize delivery.

## Verification

Run the [offline matrix](../m12b-review.md). It exercises a real two-parent merge, detached checks, incomplete coverage, lost receipts, a scoped repair and a fresh independent assessment. Public T3 interoperability and account limits require separate qualification.
