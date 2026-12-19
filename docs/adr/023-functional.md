# 023 · Reproduce functional defects before granting a repair

**Accepted** · Extends [003](003-evidence.md), [014](014-integration.md), [016](016-inspection.md) and [021](021-routing.md). Supersedes the current local adapter choice in [002](002-t3-only-remote.md) while M9 is on hold.

## Context

A failing journey may reflect a bad environment. A second report may repeat the first. Neither a diagnostic nor an agent can authorize a write. M10 must work before M9.

## Decision

T3 Code is the sole route for provider access and agent turns on every target. Keep the existing ports for future adapters. No direct fallback or Axiom remote runner exists. Deterministic local checks need no provider.

The engine owns the [report and evidence contract](../../crates/engine/src/defects.rs). A registered foreground check on a trusted local project is the executable regression. Bind a reported assertion to its exact diagnostic or generate a comparison against captured output on the selected base. Store reports without a test as unconfirmed. Keep the assertion outside the worker checkout. A journey supplies synthetic inputs and a structured failure. A passing journey is a control. Repeat a suspected failure in a fresh detached copy. A mismatch or incomplete result cannot authorize repair.

The background process owns admission. Infrastructure records intent and receipts in [schema 22](../../crates/infrastructure/migrations/0022_defects.sql) before and after each check. Group confirmed observations by project, repository and stable scenario. Preserve every observation and distinguish missing evidence. The report carries no write scope. Create at most one linked repair per defect with explicit scope, pinned registration, original check and broader suite. Continue through the existing scheduler, review and delivery gates. No scan files a public issue.

## Consequences and verification

Trusted checks inherit local process permissions. Disposable files isolate ordinary writes without providing an operating-system sandbox. Use synthetic data and keep private output in the profile. Never relaunch a lost check from recovery. An older client must refuse the migrated profile.

Verify an exact failure and a different failure, a passing control, duplicates, restart, stale input, failed integration and a reviewed correction. Compare the source checkout, references and worktree list before and after analysis. Check English and Italian views with T3 absent. Record any live qualification separately.
