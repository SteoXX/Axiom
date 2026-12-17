# 009 · One structured planning turn per run

**Proposed** · Extends [ADR 004](004-clarification-journal.md). Supersedes no earlier decision.

## Context

A planner needs the original acceptance criteria, repository conventions and permitted operations to produce a reviewable graph. A model can invent permissions or references. A lost launch receipt can leave a turn running in T3.

## Decision

[Schema 5](../../crates/infrastructure/migrations/0005_planning.sql) adds an append-only journal to the private profile. Atomically claim a run and store its immutable request, planning model, local T3 project and plan UUID before launch. The plan UUID correlates the single operation. Journal sequence and content revision are separate. Check the original project, title, provider, model, thread, turn and request before accepting a reply. Recover a lost binding only from a unique matching title and confirmed turn. Never redispatch this run.

The [engine](../../crates/engine/src/planning.rs) validates the typed suggestion against the supplied permissions. It owns task identities within the plan, criterion coverage and dependency rules. Only validated suggestions become reviewable. The planner has no worker dispatch or verification port.

## Consequences

The profile stores private request content, typed questions and validated plans. It excludes raw transcripts, malformed responses and account material. Keep secrets out of the inputs. Back up the entire closed profile before migration. Never use an older copy to authorize a repeat. Missing or inconsistent provider evidence leaves the generation unresolved. A native T3 prompt must be handled in its original thread. This route cannot enforce a provider sandbox or determine the billing class of an account.

## Verification

Run the [planning tests and live procedure](../TESTING.md#planning). Exercise cancellation, competing starts, a lost receipt and reopening the database. Verify one launch and no worker activity. Confirm v4 feature history survives migration and a newer database is refused.

## M6 planning profiles

Schema 13 adds a reader version fence for the Sol High planning variant. Previous clients cannot decode that selection when loading the project catalog. Opening an existing profile advances its version in the same migration transaction without rewriting earlier planning records. Older clients will report a newer schema before writing. Back up the entire closed profile before upgrading. Keep the upgraded journal for any operations submitted since the backup. Never replay a launch from a backup. The [migration regression](../../crates/infrastructure/tests/planning.rs) reopens both v12 routes and compares the original sessions.
