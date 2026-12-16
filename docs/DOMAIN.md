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

## Settings precedence

Built-in defaults → user preferences → project overrides → run overrides. A global hard limit remains a ceiling. Resolve once per run and show the winning source. A deliberate tightening can pause future dispatch immediately. Record it as a policy change. A later relaxation never reauthorizes paused work silently.

A multi-repository run records one revision vector and one delivery state per repository. Partial publication is visible and recoverable. There is no cross-repository atomic merge guarantee.
