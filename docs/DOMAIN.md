# Domain and persistence

A local workspace contains projects. Each project owns repository registrations and an ordered history of requests. A request may have multiple runs. A retry of one task is an attempt within a run. Re-executing the entire request creates a new run.

| Record | Identity and data | Invariant |
| --- | --- | --- |
| Workspace, project | Local profile, project ID, name, archive state | Removing a registration cannot remove source |
| Repository | Project ID, canonical local root or opaque T3 reference, base branch, checks | Never coerce a linked path to a local path |
| Environment | Local or T3 connection plus target ID | A linked host exists only through T3 |
| Request, run | Brief, attachments, criteria, workflow, effective policy revision | Preserve original intent and provenance |
| Plan, task | Plan revision, stable task ID, dependencies, scope, outputs | Graph must be acyclic with known references |
| Agent profile, session | Immutable profile revision, harness, model, execution target, external thread ID | An active session has one owner and destination |
| Attempt | Task ID, ordinal, operation key, start and observed outcome | A missing acknowledgement is unresolved |
| Decision | Owner, type, choices, expected revision, answer | Apply one answer only to its matching revision |
| Artifact, check | Content reference, type, producer, commit, invocation and result | Evidence is valid for one input revision |
| Finding | Identity, evidence, impact, severity, owner, disposition | Rewording cannot reset the retry count |
| Delivery | Repository, base and candidate SHA, PR or local ref, status | Unique publication intent per run and destination |

## State and recovery

Store current projections and an append-only transition history in SQLite. An event records run, monotonically increasing sequence, command correlation ID, timestamp and versioned payload. Write the state change and its outgoing work together. Keep artifact paths under a managed data directory. Expose orphaned paths for repair.

Use forward migrations with a tested backup and restore plan. A newer unsupported schema must produce a clear diagnostic before writes. Do not share a live database over a network drive. Never put credentials into snapshots or exports.

### M1 clarification journal

As described in [ADR 004](adr/004-clarification-journal.md), the [initial schema](../crates/infrastructure/migrations/0001_clarifications.sql) stores one full reference snapshot per revision in `clarifications.sqlite3`. The latest row is the current projection. Each append compares the previous revision and writes the next state in one SQLite statement. The run UUID correlates launch intent, the answer UUID correlates reply intent, and both are recoverable before dispatch. The first and second T3 run IDs identify the respective turns of the same thread. No conversational text or credentials enter this journal. T3 retains its own history.

The desktop uses the OS local data directory under `Axiom` or an absolute `AXIOM_DATA_DIR`. Reopen with the same T3 profile and data directory. A newer schema blocks writes. For a backup, close Axiom and copy the entire profile directory. Restore to a fresh directory while Axiom is closed. Select this copy via `AXIOM_DATA_DIR` and check the original T3 thread before resuming. The [restore test](../crates/infrastructure/tests/clarification.rs) verifies a missing answer receipt stays blocked through the copy and recovers without replay. An older copy can lack a dispatch intent, so never use it to authorize a repeat.

## Settings precedence

Built-in defaults → user preferences → project overrides → run overrides. A global hard limit remains a ceiling. Resolve once per run and show the winning source. A deliberate tightening can pause future dispatch immediately. Record it as a policy change. A later relaxation never reauthorizes paused work silently.

A multi-repository run records one revision vector and one delivery state per repository. Partial publication is visible and recoverable. There is no cross-repository atomic merge guarantee.

### M2 implementation evidence

Version 3 of the profile preserves the two existing tables and adds an optional implementation to the serialized feature journal. Old snapshots without this field remain readable. The [implementation state](../crates/engine/src/implementation.rs) records the request, exact candidate and independent check separately from the T3 binding. The same SQLite revision check protects dispatch, local commit and command intent. A newer profile cannot be opened by a version 2 client. Follow the [private profile and recovery rules](adr/006-implementation-evidence.md) before upgrading or restoring.

## Project catalog

The [catalog journal](adr/008-project-catalog.md) adds schema version 6. The local project UUID, original T3 project UUID and repository UUID serve distinct purposes. A project may have no repositories during setup. Project names and optional local T3 bindings must be unique in the current catalog, including archives. Register a trusted local Git checkout by absolute path or store an opaque T3 reference. Selecting a subdirectory resolves to its checkout root. Linked references have no local status or execution route.

Each repository records a base branch name and 1–32 verification commands, one per line using the existing implementation command parser. The catalog checks syntax and stores these defaults without validating remote branches, running the commands or granting delivery permission. Keep credentials and provider material out of these fields.

Reopen active clarifications using the original local T3 project ID. The implementation journal identifies its source, owned checkout and verification directory by canonical path. Pending planning turns match the original local project UUID and can be reopened offline. Pending launches, active workers, unresolved checks and pending publication block removal, archiving, changing the project binding and editing or detaching existing registrations. This still applies if the original folder disappears. A rename keeps the local project identity and ongoing work. Use **Refresh** after an external change or a stale write.

For a pending plan created before catalog setup, choose **New project** and expand **Reopen pending plan** under **Unassigned planning work**. Check the original local project ID and request, enter a name with the optional T3 field empty and choose **Recover project**. This explicitly preserves the local project identity and its active work. It grants no permissions or repository access. A matching T3 ID alone never assigns these plans.

## Project history and effective settings

[Schema version 7](adr/010-project-history.md) indexes durable workflow intents by project, request and run. Each run links to its latest journal revision and historical evidence, including the exact candidate, command, exit result and saved draft URL when available. A project can retain several runs of the same request. **Projects → History** shows the newest run first and saves workflow and status filters separately for each project.

The migration preserves unfinished work in its original journal. Existing plans retain their local project UUID. Earlier clarification and implementation records remain unassigned because a current checkout path or local T3 ID cannot prove historical ownership. Reopen them in their original workflow. Historical settings are marked unavailable for imported runs.

**Projects → Settings → Automation & Quality** edits user preferences, project overrides, one upcoming run for that project and hard numeric ceilings across the profile. Blank fields inherit the lower-priority value. Clear overrides and save to reset a layer. **Next run** applies once, including to a clarification or planning turn. A failed write cannot consume it. A saved change applies to subsequent starts. The run detail inspector preserves the previously recorded revision, values and sources.

A project preference of three agents may override a user preference of two. A global ceiling of five still clamps a request for seven. The project limit cannot exceed the effective global limit. The built-in global ceiling is five. Additional numeric ceilings are optional. Zero attempts or review cycles disables automatic retries or repairs. Zero concurrency is invalid. The recorded automatic merge preference requires project opt-in. Actual dispatch, review, destination authorization and paid access remain subject to their own controls.

## Background ownership and backups

[Schema 17](../crates/infrastructure/migrations/0017_coordination.sql) keeps the profile pause flag and its revision across engine restarts. A separate set of received request IDs fences repeated IPC messages. It contains no prompts, credentials or command payloads. The original workflow journals remain authoritative for external effects. A lost IPC response never grants a second attempt. An older client must refuse this version.

Before upgrading or backing up, use **Settings → Quit Axiom** and wait for the local engine to stop. Closing a window leaves the engine running. Keep the entire private profile on a local disk. A profile restored from backup may have stale references or lack a newer intent. Compare the original session, worktree and publication before taking further action. Never run two copies of a profile against the same external work.
