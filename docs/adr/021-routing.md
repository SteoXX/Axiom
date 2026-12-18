# 021 · Record model eligibility with each launch reservation

**Proposed** · Extends [013](013-schedule.md), [016](016-inspection.md) and [020](020-agent-profiles.md). Supersedes no earlier decision.

## Context

A configured choice can be inaccessible on the current account. A project may change preferences or accumulate additional history while a worker is running. Recomputing choices from today's project settings would also rewrite the explanation for a historical grant.

## Decision

[Schema 20](../../crates/infrastructure/migrations/0020_routing.sql) stores project policy revisions, decisions and observed outcomes separately. Bind the policy, comparable history and selected agent definitions to the reviewed run. Reject stale or altered submissions. The [engine](../../crates/engine/src/routing.rs) compares typed inputs and returns every candidate with its first exclusion or its score. Break ties in a published stable order. Keep explicit planning selections fixed. An authorized named fallback must independently satisfy the same target, permissions, billing and capacity checks.

Store the selection in the transaction reserving each planning revision, writer or repair attempt, and review operation. A local verification command has no model. Re-evaluate current admission and provider policy before dispatch. A changed or uncertain receipt requires inspection of the original operation. A saved decision grants no authority to launch or retry. Display recorded inputs after replay validation, leaving pre-migration runs without a synthetic explanation.

## Consequences

The set of adapters and their enforceable grants limits actual execution. Local subscription T3 exposes no per-model quota, price or entitlement receipt. Unknown dimensions do not improve scores. No fallback authorizes payment, adds a transport or changes the machine. Keep older data readable and reject incompatible clients. Preserve the original scoring when reading decisions without a scoring field. Those early schema 20 receipts weight worker quality twice. New decisions record standard or integration scoring explicitly. Changing the scoring or ordering again requires retaining the earlier replay rules.

## Verification

Run the [offline routing checks](../TESTING.md#model-routing). Test deterministic permutation, missing inputs, stale policy, incorrect target or spend, competing reservations, restart and refusal to substitute a model. Check the original policy in the desktop after changing the project.
