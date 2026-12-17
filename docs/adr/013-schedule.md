# 013 · Admit approved plan tasks in the existing capacity transaction

**Proposed** · Extends [ADR 012](012-plan-review.md), [ADR 010](010-project-history.md) and [ADR 005](005-local-feature-worktree.md). Supersedes no earlier decision.

## Context

A second in-memory semaphore would miss other windows, existing T3 turns and outstanding launches after a crash. A count of active plans would undercount parallel workers. Reusing the standalone feature index for a scheduled worker would count that same worker twice.

## Decision

[Schema 10](../../crates/infrastructure/migrations/0010_scheduler.sql) links an append-only schedule to one reviewed generation. Enqueue checks the exact M4 snapshot, endorsements, stage decision, grants and policy. Planning edits stop for that run. Use a fresh request to change scope. The Rust [scheduler](../../crates/engine/src/scheduler.rs) computes eligibility and control transitions. [SQLite](../../crates/infrastructure/src/scheduler.rs) serializes selection and reservation with other workflows using a short immediate transaction. The common history capacity calculation counts active original workflows and the slots in current task leases. It includes a controlled delegation tree in one grant. File scopes and explicitly declared exclusive resources are held for the life of that lease. No external operation runs in this transaction.

The enqueue event keeps an independent map of task IDs to approved scopes in its schedule JSON. Read this map from sequence one when projecting a lease, even after later observations. A mismatch fences worker execution and prevents admission across the same project until the reservation is resolved. Older rows have no map. Use the same conservative file conflict rule for those leases and allow structurally valid plans to reconcile. The database schema is unchanged. Earlier clients ignore the additional field and lack this protection.

[Schema 11](../../crates/infrastructure/migrations/0011_turn_observations.sql) records the confidence of standalone observations. A failed read of the original session keeps the reservation but suspends any assumption that it will finish. A cancellation concurrent with the failed read does not change the binding. A later receipt for the cancelled revision takes precedence. Version 10 clients cannot interpret these observations and must refuse the upgraded profile.

Only the holder of a new grant starts a worker. An [operation journal](../../crates/infrastructure/src/worker.rs) stores the existing feature snapshots for the owned checkout, T3 project and turn, commit and check. It compares operation, run, worker identity, cancellation and revision before new effects. The Git adapter owns checkout receipts and candidate validation. The engine reconciles only the original attempt. History projects the schedule status without writing another active planning turn. Pause stops admission. A requested cancellation preserves running and uncertain leases until a terminal observation. Worktrees are retained for inspection.

## Consequences

The in-process driver can be stopped by exiting Axiom. Reopening does not grant another start for an outstanding attempt. Explicit reconciliation without a durable launch intent atomically fences the previous owner. Any unfinished registration or checkout is retained. A lost launch receipt or interrupted check can require manual investigation. No independent service or remote executor is installed. A dedicated Linux T3 profile can disable provider delegation for a local worker. Ordinary profiles lack the required evidence. The profile, CLI installation, registered projects and local account must be trusted. The controls restrict delegation tools and do not sandbox a worker's shell.

## Verification

Run the [scheduler checks](../TESTING.md#scheduled-workers), including two SQLite connections, release after a confirmed stop, queue order across restart, unknown launch, alias-free worktree and detached verification. Keep the profile private and back it up while closed before upgrading. An older client must refuse the newer schema.
