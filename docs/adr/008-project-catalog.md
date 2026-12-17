# 008 · Keep registrations separate from execution and checkout ownership

**Proposed** · Extends [ADR 004](004-clarification-journal.md) and [ADR 005](005-local-feature-worktree.md). Supersedes no earlier decision.

## Context

A project can own several repository registrations. A path can disappear, an alias can identify an existing checkout, and an earlier engine may still have unresolved work. A registration grants no right to delete a checkout or to run checks.

## Decision

Append a revision of the [catalog](../../crates/infrastructure/migrations/0006_catalog.sql) to the private profile for each accepted change. Keep the stable local project UUID separate from an optional original T3 project UUID. Use the local Git top-level path and filesystem identity when checking aliases. Store an opaque T3 reference verbatim in a distinct variant. Never convert between variants during repair.

Derive active work from the latest original journals. Check the observed work revisions together with the catalog revision in one SQLite insert. A concurrent change invalidates the append. Perform all Git and filesystem inspection outside the transaction. Preserve active bindings until the original workflow permits release.

## Consequences

The catalog and its history include private paths and verification commands. Keep secrets out of the fields and protect backups. A detached entry no longer reserves its path. A new attachment receives a new identity. A repair keeps the existing identity and relies on the operator to identify the moved checkout. The previous registration and all run evidence remain available in storage after removal. Archived projects reserve their registrations. Existing implementation and delivery controls still require their own explicit inputs.

## Verification

Run the [offline catalog checks](../TESTING.md#project-catalog). Inspect a moved checkout and its staged index, work files and remote configuration after repair and removal. Reopen an upgraded profile during active work and try to detach it.
