# Planning, scheduling and recovery

## Plan contract

A model proposes a typed plan. Rust validates and schedules it. Each task declares a stable ID, prerequisites, project and repository scope, read and write areas, agent role, required capabilities, target, acceptance criteria, expected outputs and verification commands. Keep model suggestions separate from the resolved route.

Reject cycles, unknown repositories, unsupported remote operations, missing checks, unreachable tasks and conflicting permissions before dispatch. Plan edits create revisions and invalidate affected approvals. Keep the rationale for choosing a single worker or a parallel graph.

### Compiling a brief

The [planner](../crates/engine/src/planning.rs) takes a frozen project, request, run, brief, ordered criteria and repository grants. Supply repository conventions and verification commands explicitly. The caller is responsible for binding trusted catalog grants to the selected project, request, run and authorized local T3 destination before generation. The desktop must obtain those grants from the catalog. A proposal cannot supply its own grants. Read-only context may come from a repository with no verification commands. Each check requires the Check capability in its own repository.

A narrow request can require one task with `single_task`. A planning model may either ask a blocking question or suggest a graph with a rationale. Every check identifies its repository, one-based criterion number and an exact allowed command. The containing task owns that check. A required criterion without an owner and check invalidates the plan.

[Validation](../crates/engine/src/planning/validate.rs) allows one to 64 tasks with stable IDs and one final result reachable from every task. Dependencies must order overlapping writes against reads and writes in the same repository. Repository-relative prefixes use forward slashes and `.` for the whole repository. Write access requires matching read scope. A verifier cannot request writes. This route supports only local targets. Structural validation cannot prove semantic agreement between free-text instructions or that a command tests the stated behavior. Review those before approval. Checkout isolation and real path containment remain execution responsibilities.

The standalone planning example records a valid graph as `NonExecutable`. Desktop requests with catalog permissions enter `Review`. A model clarification becomes `NeedsInput`. Native T3 work remains `NativePending` on the original thread. No outcome launches a worker or runs the proposed commands. See [ADR 009](adr/009-planning.md) for restart behavior and [testing](TESTING.md#planning) for the example.

### Review in the desktop

The [desktop](../apps/desktop/src/planning.rs) supplies separate read and write prefixes and exact check commands for each selected local registration. Replacing a registration clears its selection and saved permissions. The operator must select it again and authorize a new request. Every catalog-bound append checks the current project, T3 binding, selected registrations and frozen policy. Missing or changed grants stop the transition. Live provider availability and billing remain separate. Authorize one Codex planning turn at a time through the configured T3 project. No paid fallback is configured.

The [review engine](../crates/engine/src/planning/review.rs) unions declared and reported impacts. The engine adds a multiple-repository impact when the validated task scopes use more than one repository, including read-only scopes. Merely making an extra repository available does not trigger confirmation. Explicit declarations from the operator or model stay in effect. An empty impact list means a simple plan. Missing assessment is an invalid response. Semantic classification relies on the operator and model. The resulting labels explain the [confirmation decision](PRODUCT.md#autonomy). A manually edited plan or replacement for an existing graph always needs fresh approval. Rejection clears the plan’s approvals. Replacing a task creates a revision even on a previously declined plan.

The [journal](adr/012-plan-review.md) preserves the latest graph through task questions. Continuing after an answer starts a new operation within the same request and run. The new revision has a distinct T3 title. Switching projects preserves the original operation and cannot send a late result to another project. On return, **Reopen last planning run** leads from the original draft to its recorded launch. Reopening or refreshing review reads the current catalog. Changed registrations, a changed T3 project or an archived project leave the plan read-only and hide prior approval indicators.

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

### One local feature

[Issue #7](https://github.com/SteoXX/Axiom/issues/7) uses the [local worktree decision](adr/005-local-feature-worktree.md). Supply the absolute checkout root and an existing external directory outside all checkouts. Use one profile and one active feature. Git resolves HEAD to a commit before preparation. Source edits never enter the new worktree. Every fresh request gets a new UUID, branch `axiom/<uuid>` and path `<external directory>/<uuid>`, even for identical briefs.

| Durable phase | Action after restart |
| --- | --- |
| Preparing | Verify the original registration, path, branch and private ownership receipt. Leave partial or conflicting work untouched. Cancellation cannot supersede a pending Git creation. |
| Collision | The path was occupied before Git creation. Leave it untouched and permit a new request with a fresh identity. |
| Prepared, Registered | Inspect the checkout. No thread launch has been requested. Explicit cleanup is available. |
| Registering | Keep the checkout. Registration without a verified T3 project UUID requires manual reconciliation. |
| Launching, Bound | Verify ownership and look up only the original project and thread. Require a matching operation marker and turn before accepting progress. |
| Rejected | A confirmed model rejection and empty project allow cleanup or a fresh request. Never select another model automatically. |
| Removing | Confirm absence of both the checkout and its Git registration. Never repeat removal on an uncertain path. |
| Removed | No further action. The branch and T3 records remain. |

Cancellation is recorded independently of the phase. It never removes files or implies a running provider stopped. Cleanup of a bound run requires a fresh terminal observation. The [Git adapter](../crates/infrastructure/src/git.rs) checks ownership again, refuses staged, unstaged, untracked, ignored and hidden index changes, then uses ordinary `git worktree remove` without force. Keep other writers out of the checkout during cleanup. The original checkout and unrelated worktrees are never cleanup candidates.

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

On engine startup, [reconciliation](adr/019-interruption-recovery.md) first reads the saved sessions, owned Git refs, candidates and pending deliveries. Previously authorized scheduling resumes after that pass. The Inbox shows the operation that needs attention and offers **Check original status**. This action reads the original receipt and cannot submit the effect again. **Dismiss notice** is available only for terminal failures or invalidated results. It preserves the recorded outcome and any checkout. Checks and scheduler transitions have one owner per worker operation. A completed turn awaiting verification retains its slot and points to **Reconcile and continue** in Pipeline. Each pending publication identifies its repository and operation. A linked session remains a T3-only target. Timeouts, unavailable routes, explicit quota reports and requested cancellations retain their separate meaning while the engine waits for proof of the outcome.

## Approved plan admission

[Issue #16](https://github.com/SteoXX/Axiom/issues/16) uses [ADR 013](adr/013-schedule.md). Enqueue accepts only a current catalog-bound M4 plan with automatic or explicit approval. Confirmation of execution is separate. A model cannot supply provider controls, slots or resource grants. A task may declare exclusive resource names through the trusted requirements map. Use the same name for users of the same port, database, output directory or verification environment, including across projects.

The least recently served project gets the next compatible grant. A new project joins behind existing waiters and ahead of the most recently served project. Ties use enqueue order. A waiting group can drain capacity before smaller jobs consume it again when confirmed running workers can release enough slots. This also covers single workers with narrower frozen limits. Conflict priority uses the last grant within the run, independently of project rotation. This prevents a sibling run from costing an older waiter its place for files or named resources. Pending work and reservations use the same projected queue.

A new planning, clarification or implementation start yields a contested slot to an eligible scheduled task. Each start checks the current T3 server before opening the write transaction. An old worker receipt can still restrict capacity, but cannot give an unavailable worker priority over a standalone turn. Planning turns in progress, clarification turns asking or finishing, and bound implementation turns with a running receipt all count toward a possible future release. A failed inspection removes that expectation until the same turn can be observed again. The journal stores changes in observation confidence separately from the workflow revision. Cancellation alone cannot restore confidence. The transaction still charges every occupied slot until a terminal observation. Standalone admission uses the same resource priorities as reservation, so a lower-priority waiter cannot veto unrelated work. A rejected intent rolls back and consumes no next-run override. It receives no slot until eligible. Never assume an unknown turn will finish to make room. Other compatible projects can still use the remaining slots. A blocked dependency or an opaque group holds no slots.

Enqueue saves each approved task’s repository, read and write scopes separately from the plan. A changed scope or unsupported task target blocks further execution of that task. Its outstanding lease retains capacity and named resources and blocks file admission across the project. Other projects may still use compatible slots. Schedules created before this snapshot was available also hold the project while active. A structurally valid legacy plan can still reconcile its original worker.

Attempts, grants and cancellations survive restart. A frozen override remains in effect across unrelated edits and equivalent numeric values. A later numeric tightening or current hard ceiling can restrict admission. The dedicated provider limit applies to earlier workflows even with no worker leases. A paused queue needs an explicit resume after any settings change. User global concurrency bounds project and run overrides. Tightening a limit leaves existing leases intact. No automatic retries are enabled.

Canvas can start approved graphs with one registered command per local writer and ordered local checks for read-only integration tasks. See [ADR 014](adr/014-integration.md). Use the [qualified profile](TESTING.md#scheduled-workers). Axiom checks the registered branch against its pinned commit and verifies the candidate's file list against the approved write prefixes before executing the independent check. An out-of-scope change may remain in an isolated branch for inspection. No worktree is automatically cleaned. The graph and keyboard list show the same state. **Reconcile and continue** inspects outstanding operations and resumes admission of previously authorized, unpaused work across the profile. A missing receipt never releases an agent that could still run. Canvas keeps observation errors on the affected run when the operator switches projects. A failed observation can leave both a diagnostic and an unresolved lease. The qualified CLI lacks a stop operation. Use T3 to stop an active turn and reconcile its recorded outcome.

When an active task's saved scope differs from its approval, Canvas keeps the reservation and stops automatic inspection. Inspect the recorded operation and, if a worker was launched, its original T3 turn. Preserve any branch and checkout. A fenced reservation requires manual recovery of the original journal and inspection of the original outcome. Refreshing or granting more permissions cannot repair it. Never replay a launch from a backup. A changed or unverifiable scope detected before any new grant requires a fresh request, including for previously queued legacy tasks.
