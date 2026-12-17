# 010 · Freeze settings and project ownership with the first run intent

**Proposed** · Extends [ADR 008](008-project-catalog.md) and [ADR 009](009-planning.md). Supersedes no earlier decision.

## Context

A path, T3 project binding or preference can change while a run is open. Looking up current registrations during replay can move another project's work into the wrong history. Saving settings after dispatch can lose the policy that applied to the first effect.

## Decision

Use the [version 7 migration](../../crates/infrastructure/migrations/0007_history.sql). Expose current projects through a SQLite view of the last catalog snapshot. Keep the original clarification, implementation and planning journals authoritative. In the same short write transaction as each workflow append, index the request, run, revision, status and evidence summary. Failure to index rolls back the workflow intent. Never call Git, a provider or a shell inside that transaction.

Use the explicit planning project. At the first new clarification or implementation intent, require a unique current match on the local T3 binding or canonical source path respectively to associate the request. Otherwise retain it without a project. A later registration cannot claim earlier history. Project removal leaves historical owners intact. The original implementation and clarification workflows use one request per run and retain their existing UUID as the request key. Planning retains distinct request and run IDs and allows further runs of the same request with unchanged intent.

Capture the settings revision, effective values and winning sources once at the first successful intent. Store versioned overrides for the user, individual projects, one upcoming run per project and profile-wide numeric ceilings. Clear the upcoming overrides in that same transaction. Compare the last settings revision on edits. Store filter choices separately by local project UUID.

## Consequences

Earlier profiles lack proof of the local project owner for clarification and implementation runs. Their history remains unassigned. Original workflow recovery and the active-work guard continue to use the original journals. Imported plans keep their recorded project UUID. If a pre-v7 request ID identifies conflicting intents, qualify its secondary index key by run without modifying either the original ID or the journal. An imported run ID shared by distinct workflows is likewise disambiguated in the index by workflow. New conflicting requests are rejected. Imported runs have no historical policy snapshot. Opening a profile can require a one-time scan of its journals. Back up the entire closed profile before migration. Never use an older copy to authorize a repeat.

The profile contains private request information and verification metadata. Keep it private and keep secrets out of settings, commands and briefs. The reference-only clarification journal contributes no conversation text. Historical checks describe one recorded candidate. They cannot authorize a new operation. Recording a policy does not dispatch workers or change approval or billing permissions.

## Verification

Run the [project history checks](../TESTING.md#project-history-and-settings). Verify the frozen M2 fixture, the v6 migration, isolation after reassignment, a rejected cross-project request, competing starts and source attribution under both soft preferences and hard ceilings.
