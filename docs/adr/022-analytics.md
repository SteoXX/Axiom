# 022 · Derive project analytics from original receipts

**Proposed** · Extends [010](010-project-history.md), [018](018-background.md) and [021](021-routing.md). Supersedes no earlier decision.

## Context

An outstanding reservation can survive a restart and many status updates. Counting every event as a turn or treating waiting time as human work gives misleading totals. Run journals also contain material that should never enter a report.

## Decision

Read the original project and workflow journals in one [snapshot](../../crates/infrastructure/src/analytics.rs). Count distinct starts, confirmed bindings, control transitions and final check receipts. Retain the selected model and reasoning level separately from evidence of usage. The [engine](../../crates/engine/src/analytics.rs) keeps missing amounts optional. It can aggregate a quantity only when the full group reports it. Separate measured and estimated human-time subtotals and count missing entries.

[Schema 21](../../crates/infrastructure/migrations/0021_active_time.sql) appends optional operator observations of active seconds with their method, IPC command ID, timestamp and payload version. The timeline and report use the same receipt view, including the latest review, publication and budget answer. Only the profile owner accepts a matching run, project and entry revision. Clearing a value appends an unknown. Recovery cannot infer an observation from elapsed time. The reporting path has no provider, routing or admission authority.

Allowlist export fields in a separate versioned JSON representation. Include units and closed provider and model names. Exclude project, run, task and remote identifiers, files, repository locations, prompts, answers, commands and review text. Write a new file under the local application profile only on request.

## Consequences

The report can be examined offline. A successful command, model opinion or published artifact cannot establish independent acceptance. Provider amounts remain unknown when the original adapter supplied no measurement. The local report still contains operational statistics. Sharing it is a separate operator action.

## Verification

Run the [analytics tests](../TESTING.md#run-analytics) including migration, an interrupted turn, a local verifier, a stale edit from another client, a recorded zero, partial coverage and a private export canary. Require the desktop smoke to inspect the actual file on every platform.
