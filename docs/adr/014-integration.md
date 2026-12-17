# 014 · Pin a Git revision per repository and integrate the exact predecessors

**Proposed** · Extends [ADR 013](013-schedule.md) and [ADR 006](006-implementation-evidence.md). Supersedes no earlier decision.

## Context

A worker may read a versioned contract from another repository. Two successful siblings can each descend from that contract without including each other's changes. The final check must consume both. A thread receipt or a moving ref alone cannot identify that input.

## Decision

[Schema 12](../../crates/infrastructure/migrations/0012_integration.sql) stores the selected registrations and source commit IDs with the authorized schedule. Git reads run outside SQLite write transactions. Each new grant records the task's transitive prerequisites and their exact successful operations before composing any Git objects. The original lease remains the only capacity claim. A new task has one writable repository or runs authorized checks without starting a model.

For each scoped repository, recheck the registration, recorded base ref, original worker session, worker branch and verification copy. Remove ancestor tips already contained in another contribution. Fold the remaining tips in task ID order. Fast-forward an ancestor, otherwise use Git merge-tree and commit-tree with ordered parents, a fixed identity and a timestamp one second after the later parent. Before reporting a conflict, pin both tips under `refs/axiom/conflicts/<commit-id>`. This keeps intermediate commits reachable even when a later contribution conflicts. Create each ref only if absent. Accept an existing direct ref only for the identical commit. Reject an existing symbolic ref before the create-only Git update, including when its target is absent. A conflicting ref blocks the operation without replacement. Keep external ref writers out of this namespace during composition. On older Git the symbolic check and the update are separate calls. Retain these refs with the original worker branches. No source branch moves. Independent tasks may continue.

Record the vector of full commit IDs and the identities of owned checkouts before creating them. A writer starts in a separate branch at its vector entry. Additional scoped repositories are available through detached copies at their own entries. A verification task executes only the registered commands. Each command requires a separate durable intent and acknowledgement from the holder of the original launch grant. Reconstructing a reservation confers inspection rights only. A lost foreground check outcome remains unresolved. On Unix a remaining member of the checker’s process group also prevents a confirmed exit. Keep checks in the foreground and disable persistent build servers. A command that deliberately leaves its group is outside this ownership model. Every successful result is conditional on the same dependency operations, worktrees, candidate vector and verification copies. Invalidating a successful predecessor revokes completed descendants. A replacement needs an explicit retry and new verification.

## Consequences

The extra copies use disk space. Keep owned worktrees and evidence for inspection. Every generated path remains retained until a deliberate cleanup. Git checkouts separate revisions and provide no process sandbox. Read instructions identify the approved paths inside a full checkout. Commands and providers must be trusted. Named resources coordinate cooperating Axiom tasks on this controller. They cannot reserve ports against other software. Use the same Git implementation and compatible merge configuration for reproduction.

## Verification

Run the [Git scenarios](../../crates/infrastructure/tests/parallel.rs) and [approved graph tests](../../crates/infrastructure/tests/review_tests/graph.rs), then follow the [live procedure](../TESTING.md#integrated-plans). Check cancellation and interruption, preserved conflicts, a changed predecessor and a fresh verification vector. Back up the entire closed profile before migration. Never replay a launch from a backup.
