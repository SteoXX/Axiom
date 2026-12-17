# 005 · One Git worktree per local feature

**Proposed** · Extends [ADR 004](004-clarification-journal.md). Supersedes no earlier decision.

## Context

A user's checkout can contain staged, unstaged and untracked changes. A thread launched with a filesystem path can resolve to a sibling T3 project. A Git branch name and path can both be reused after a worktree is removed.

## Decision

Axiom creates one local Git worktree at the committed source HEAD. Each run gets a UUID, an external path and a new branch. Record ownership in the profile and in the per-worktree Git administration directory after a successful checkout. Register that checkout as a dedicated T3 project and request the thread by project UUID. Require the [local T3 configuration](../PROVIDERS.md#local-feature-checkout) used for qualification. Linked projects remain outside this adapter.

Use the [version 2 migration](../../crates/infrastructure/migrations/0002_features.sql) to add a separate feature history to the profile database. Record the qualified local T3 version, provider, model and reasoning effort with each run. Append intent before Git creation, T3 registration, thread launch and Git removal. Compare revisions in the same statement as the append. Complete the provider checks and recheck ownership and HEAD before reserving launch. A cancellation recorded during these checks invalidates that reservation. A cancellation after reservation must assume the turn may have started. Keep local paths private and exclude conversation text, credentials and command output.

## Consequences

The [engine](../../crates/engine/src/feature.rs) operates on the latest feature only. Older retained worktrees, branches and T3 project records remain available for manual inspection. Cancellation stops new dispatches and records the request even when the provider cannot stop a turn. A missing receipt never authorizes a second launch. A crash before the ownership receipt or an ambiguous registration can require manual reconciliation. Cleanup is explicit and requires exclusive use of the checkout while Git verifies and removes it. No branch or T3 history is deleted.

Run Git in a Unix process group or Windows job. Cancelling the task or exceeding the 60-second command deadline terminates its helpers. Limit captured output to 16 MiB per command. Incomplete Git checks, including a file list above that limit, block cleanup.

## Verification

Run the [offline tests](../../crates/infrastructure/tests/feature.rs) and [migration checks](../../crates/infrastructure/src/lib.rs) with `cargo test --locked -p axiom-infrastructure`. Confirm that loss of a creation, launch or removal acknowledgement recovers by observation, and that reuse of the same path and branch cannot confer ownership. Check actual provider isolation separately with the [live procedure](../PROVIDERS.md#live-isolation-check).
