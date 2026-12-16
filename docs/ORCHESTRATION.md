# Planning, scheduling and recovery

## Plan contract

A model proposes a typed plan. Rust validates and schedules it. Each task declares a stable ID, prerequisites, project and repository scope, read and write areas, agent role, required capabilities, target, acceptance criteria, expected outputs and verification commands. Keep model suggestions separate from the resolved route.

Reject cycles, unknown repositories, unsupported remote operations, missing checks, unreachable tasks and conflicting permissions before dispatch. Plan edits create revisions and invalidate affected approvals. Keep the rationale for choosing a single worker or a parallel graph.

## Example

A customer requests a new search filter in an API and a desktop client.

```mermaid
flowchart TD
    C["Agree query and response contract"] --> B["Implement API"]
    C --> F["Implement client"]
    B --> I["Integrate both worktrees"]
    F --> I
    I --> E["Run end-to-end search scenario"]
    I --> R["Review exact candidate"]
    E --> D{"Current checks and review pass?"}
    R --> D
    D -->|Yes| P["Prepare delivery"]
    D -->|No| Q["Bounded repair or decision"]
```

Both branches start from the committed contract. The integrated scenario must prove that a filter selected in the client changes the returned results. Two successful unit suites alone do not prove this.

## Dispatch

1. Select ready tasks fairly across projects. An unresolved prerequisite, missing permission or occupied exclusive resource makes a task ineligible.
2. Reserve project, global and provider capacity together. Include Axiom-managed descendants. Disable uncontrolled fan-out when a hard limit cannot be enforced. Show any unobservable provider-internal work as such.
3. Isolate concurrent writers. Pin the base SHA, allocate unique worktrees, ports and test databases, and record ownership. Use supported T3 operations for linked work. Never pass a linked path to local Git.
4. Save the operation key and intent before launch. Correlate reported events with the original session. Waiting for a human frees active compute capacity once execution has stopped.
5. Collect artifacts, verify prerequisite revisions and integrate in a reproducible order. Preserve competing changes on conflict. Recheck the integrated result through the [quality policy](QUALITY.md).

## Run states

| State | Expected behavior |
| --- | --- |
| Draft, planning, ready | Editable input, validated graph, then admission checks |
| Running, verifying | Track attempts, evidence, reviews and limited repairs |
| Waiting for input, capacity or provider | Show the precise reason and next permitted transition |
| Paused, reconciling | No speculative writes. Compare original state to observed facts |
| Ready for delivery | Current checks complete, publication or merge policy still applies |
| Delivered, failed, cancelled | Preserve evidence, unresolved effects and cleanup status |

Pause stops new work. Cancel requests termination of active sessions where supported and records anything still running. Neither action discards changes. Retry applies to a known failed action. Resume continues the recorded plan. A fresh run has a new identity.

## Recovery table

| Failure | First action | Safe outcome |
| --- | --- | --- |
| Thread launch response lost | Look up original operation and thread through the adapter | Reattach, or request reconciliation if ambiguous |
| T3 disconnects | Retain target and thread identity | Wait for T3. Never launch a replacement locally |
| Quota exhausted | Consult the allowed fallback policy and actual quota signal | Wait or choose an authorized route on the same target |
| Check interrupted | Verify process exit and candidate | Re-run repeatable checks only when safe |
| Commit or PR result lost | Query the recorded branch, base, head and PR | Reuse the matching result. Resolve ambiguity before retry |
| Candidate changes after review | Invalidate old evidence | Re-run required checks before delivery |

Closing the UI does not stop the M7 local engine. A powered-off coordinating computer cannot advance Axiom steps. See [linked execution](adr/002-t3-only-remote.md).
