# 020 · Freeze project agent definitions before the first turn

**Proposed** · Extends [010](010-project-history.md), [012](012-plan-review.md), [013](013-schedule.md) and [018](018-background.md). Supersedes no earlier decision.

## Context

A project can edit or reassign a role while a plan is outstanding. A saved profile ID alone cannot reconstruct an old prompt, model or permission grant. Neither a profile nor an agent instruction is an authority to widen access.

## Decision

[Schema 19](../../crates/infrastructure/migrations/0019_profiles.sql) appends project catalogs with an expected revision. The engine defines twelve immutable roles with stable IDs. Creation and duplication allocate fresh IDs. Save and reset append revisions to the same copy. Only custom definitions and selections need catalog storage. IPC version 2 sends typed changes to the owning engine.

Capture all three selected definitions, including built-ins, with the run's first catalog-bound plan intent. Compare the submitted settings against the engine's own project snapshot in that transaction. Retain the full definition, catalog and profile revisions, and effective delegation depth in the journal. Keep historical runs without profiles readable. A later model or permission change cannot alter their evidence or reauthorize work.

Intersect each managed child with its ancestors and project. Transfer its launch allowance from the parent and subtract a level of depth. Count reserved launches, including unresolved starts. Acknowledgement timeouts leave uncertain operations for inspection. Keep local verification commands independent of the model budget.

## Consequences

The catalog and run history contain private instructions. Store only binding IDs and keep credentials in the OS credential store. The dedicated local T3 worker policy disables native delegation. This CLI cannot enforce custom file or tool allowlists or install new skill and MCP bindings. Preserve those preferences for editing and refuse affected launches. A linked preference cannot grant local execution. A paid preference cannot authorize spending.

## Verification

Back up the closed profile before migration. Run the [profile checks](../TESTING.md#agent-profiles) against temporary profiles. Exercise competing edits, stale and altered submissions, lost receipts, a restart, a tightened limit and a denied child. Older clients must reject the new schema and incompatible IPC version.
