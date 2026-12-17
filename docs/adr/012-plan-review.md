# 012 · Review a local planning revision under its original policy

**Proposed** · Extends [ADR 010](010-project-history.md) and [ADR 011](011-decisions.md). Supersedes the one-turn-per-run restriction of [ADR 009](009-planning.md) for catalog-bound requests after an explicit answer.

## Context

A question can interrupt planning. A user may update registrations, change preferences or edit an approved graph in another window. A model has no authority over those changes. An answer to a task question must preserve the rest of the graph.

## Decision

[Schema 9](../../crates/infrastructure/src/lib.rs) protects older clients from reading the new review snapshots. The [planning journal](../../crates/infrastructure/src/planning.rs) checks the selected local registrations, T3 project and recorded settings under the same write lock as each transition. Initial intent and the first settings freeze commit together. Planning, clarification and implementation check shared project and global capacity in the same transaction that reserves the operation. Native T3 questions retain capacity until inspection because they can coexist with background work and resume outside Axiom. Local planning questions follow a completed turn. An explicit model rejection releases the reservation only after a project-scoped lookup proves the original launch is absent. Keep private checkout paths in the profile. Give the planning turn the repository names, IDs, permitted areas and commands.

The desktop uses protocol 3. Each launch has one turn with a title containing the plan UUID and content revision. A reply must include a typed impact list or a question. Confirmation follows the frozen autonomy policy, declared impacts, the number of repositories used by validated task scopes and reported impacts. Planning records a disposition and per-task approvals. No disposition starts implementation, verification or publication.

[Review](../../crates/engine/src/planning/review.rs) checks the displayed snapshot before any edit. A conditional append rejects competing changes. Revalidate the whole graph and invalidate the changed task and all descendants. A task question keeps the original graph and invalidates the affected branch. Only an explicit continuation after a recorded answer can reserve another turn. It keeps the original request, plan, run, model, permissions and settings. The planner receives prior answers and tasks as data. A replacement graph needs fresh confirmation, retaining prior task approvals only on unchanged, independent branches.

## Consequences

A lost receipt permits inspection of the original operation only. Before a continuation, the complete prompt must fit the T3 input limit. A missing registration or changed destination blocks approval. Reopening review compares the original registrations and T3 project with the current catalog. A stale plan remains visible as read-only. Earlier plans without captured catalog grants remain inspectable. Start a new request to use those repositories with the review workflow.

## Verification

Run the [review checks](../TESTING.md#plan-review). Include invalid dependencies, stale controls, a lost launch receipt, a concurrent settings change, restart and a task answer followed by a changed predecessor.
