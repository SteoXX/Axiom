# 011 · Bind each answer to its original planning snapshot

**Proposed** · Extends [ADR 009](009-planning.md) and [ADR 010](010-project-history.md). Supersedes no earlier decision.

## Context

An operator can reopen a project offline, switch requests or answer from two windows. Another writer may already have answered or changed the candidate. A native T3 question has a different owner and no public conditional answer operation in the qualified CLI.

## Decision

Use the [planning journal](../../crates/infrastructure/src/planning.rs) as the authoritative inbox. Each immutable question has the plan UUID and journal sequence of its original row. Only the latest entry for its run can accept a reply. The [engine](../../crates/engine/src/decisions.rs) checks that identity, project, request, run, content revision, owner and optional candidate SHA. A conditional append stores the question, selected option and free text together in a clarified snapshot. The same transaction records the history entry. Changing a task or candidate must first replace the pending snapshot. The original plan and prior responses remain in the journal.

Schema 8 prevents older clients from reading the new states or reconstructing a different launch prompt. Absent protocol fields identify version 1. Version 2 supports structured choices with optional plain-text wireframes. Keep private answers in the profile. Never open a URL or render markup supplied by a model.

## Consequences

One run exposes one current question. Other runs remain available. No reply grants permission or starts a worker. A clarified request waits for the next planning action. The planning operation remains a single turn. Native questions stay with the original T3 thread until an authenticated observation changes the journal. Rechecking a native question verifies the displayed identity after CLI discovery and observes only that snapshot. A concurrent change invalidates the response even when the observation would leave the question pending. Opening a verified link passes the original thread reference to the system browser.

## Verification

Run the [decision suite and desktop procedure](../TESTING.md#decisions). Check upgrading a version 7 profile, racing replies, reloading the saved answer, invalidating a decision with a changed head, rejecting native replies and preserving another run's pending question.
