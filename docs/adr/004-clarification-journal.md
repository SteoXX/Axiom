# 004 · Persist clarification intent before invoking T3

**Proposed** · Extends [ADR 001](001-local-engine.md). Supersedes no earlier decision.

## Context

The local CLI may launch a thread or deliver a message before the desktop receives a receipt. A crash or timeout cannot prove the command had no effect. T3 owns the conversation and the running turn.

## Decision

Use one [versioned SQLite journal](../DOMAIN.md#m1-clarification-journal) per Axiom profile. Each append atomically checks the previous revision and writes a timestamped reference snapshot. Reserve a fresh operation UUID before each launch or answer. Release the database transaction before CLI work. The snapshot retains the execution profile, project, operation and turn references, phase and revision. Keep user text, model output and provider credentials out of the journal.

## Consequences

One active clarification can block this profile until the original operation is reconciled. On restart, inspect the saved thread or look up a unique matching launch in the original project. Never replay a command based on a missing receipt. A verified model rejection with no matching thread or a verified terminal turn permits a new request. An ambiguous observation leaves the previous intent in force. A restored profile relies on the same T3 history.

## Verification

Run the [offline journal tests](../../crates/infrastructure/tests/clarification.rs) for concurrent answers, lost receipts, reopening and restoring a closed profile to a fresh directory. Check the [live procedure](../PROVIDERS.md#local-clarification) separately with an authorized account and disposable project.
