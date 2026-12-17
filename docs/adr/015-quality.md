# 015 · Persist repair reservations and budget decisions

**Proposed** · Extends [ADR 003](003-evidence.md), [ADR 010](010-project-history.md) and [ADR 013](013-schedule.md). Supersedes no earlier decision.

## Context

A new candidate revision or agent can revisit the same unresolved problem. Two windows may try to authorize the same batch or answer an exhausted budget at the same time.

## Decision

[Schema 14](../../crates/infrastructure/migrations/0014_quality.sql) keeps the original run as the candidate lineage. A repair operation records the complete set of stable problem keys and the resulting counters in an immediate transaction. The first review is free. Check the entire batch before charging one cycle and one attempt per problem. Each denial stores the exact unresolved subset returned for that operation. A replay returns this original receipt without launch authority. Reusing an operation for a different batch fails. Only verified resolutions can end streaks. The review transaction binds each receipt to the completed schedule sequence, nonempty revision vector, review operation, current budget event and exact problem IDs. A stale receipt cannot clear a later intervention. No standalone action can reserve a repair or clear a streak. The caller must persist the matching review intent in the same transaction before any external work.

Use the same frozen settings and tighter live limits as worker admission. Scheduler attempts remain attached to their task and original run. Record exhausted tasks when a failure or invalidation settles, or on retry if limits tightened. Retire exhausted queued retries in the settings transaction, including paused schedules. During migration, apply the saved limits to existing queues before accepting any settings edits. Admission also checks the entire queue before committing the next grant. Keep unrelated work eligible.

## Consequences

The [repair journal](../../crates/infrastructure/src/quality.rs) records one decision for the exhausted batch, with its run, limiting problems, ceiling and usage. Repeat requests for a stopped problem return that decision until verified resolution ends the streak. The active projection removes resolved keys from mixed decisions and retires empty questions. A recurrence may spend a remaining cycle. Versioned decisions and answers retain their sequences, command IDs and original payloads. An overall cycle stop applies to the whole run. Inbox answers are single-use and preserve the original stop. Neither increasing a ceiling nor changing agents authorizes a stopped operation. The journal stores keys and counts. Evidence and candidate details belong to the originating task and review records.

## Verification

Back up the closed profile before migration. Run the [policy checks](../QUALITY.md#using-and-checking-the-policy) on an isolated copy. The v13 fixture preserves frozen settings and creates no artificial reservations. Earlier clients must reject the new schema. Do not retry a launch based on an older backup.
