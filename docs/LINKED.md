# Qualifying a linked T3 environment

[Issue #6](https://github.com/SteoXX/Axiom/issues/6) tested an Ubuntu controller and a macOS target through T3 Code. Axiom checks links and guides an operator to T3. The operator starts a dedicated parent in T3 and follows the child there. Axiom cannot dispatch or reconcile linked threads. [ADR 002](adr/002-t3-only-remote.md) assigns those operations to T3.

## Automatic dispatch is disabled

[Issue #48](https://github.com/SteoXX/Axiom/issues/48) remains open. On T3 Code 0.1.16 even a reachable link with full access allows only inspection in Axiom. Selecting an ID does not schedule a task. The [scheduler](../crates/engine/src/scheduler.rs) checks task targets, repository grants and catalog registrations before enqueue, when reading the queue and when reconstructing a launch. A saved graph with a linked target cannot obtain a local lease. If the saved bindings of an active operation no longer match, Axiom keeps its outcome unknown and its slots and resources reserved. It cannot inspect that operation locally or infer completion from a missing local worker. The original project remains busy even if the task names another project or has lost its repository scopes. If the scopes are missing, Axiom blocks new tasks in that project because it cannot identify which files the worker still owns. Other projects can still use available capacity. Axiom refuses local evidence checks for unsupported bindings without revoking a previous result.

A missing saved plan or original task is a storage error. Scheduling stops because Axiom cannot reconstruct the reservation safely. Its charge remains in the journal. Recover the original graph before attempting reconciliation.

Select an unresolved run ID in **Projects** to open that specific run in **Runs**, then open **Plan review**. A restored linked schedule shows a warning instead of local recovery controls. Check the original environment and task in T3 Code without starting a replacement. For a mismatch between the saved project or repository references, compare the plan with the original registrations in **Projects**. The inspector shows the saved task’s T3 environment ID when present. Otherwise it shows the linked IDs from grants for the task’s scopes and checks. It excludes unrelated repositories. A queued task with no attempt stays labeled as proposed. For an active reservation the inspector keeps the unknown outcome, reserved slots and original operation ID visible.

The following findings come from the public 0.1.16 source and CLI help. No Axiom-initiated two-machine run has been verified.

| Public route | What prevents qualification |
| --- | --- |
| [Host CLI](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/docs/user/outside-agents.md#host-scripts-t3-thread) and a T3 parent | `t3 thread start` has no linked selector. Asking a parent model to delegate cannot enforce one call with the specified target. [Thread output](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/cli/thread.ts#L1212-L1251) cannot establish the exact tool arguments or count of children. |
| Outside MCP client | T3 [hides `delegate_task` and `task_status`](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/mcp/toolkits/orchestrator/tools.ts#L94-L121) from outside clients. [`t3_thread_launch`](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/mcp/toolkits/project/tools.ts#L138-L192) can name an environment and project but creates a top-level thread. An outside caller cannot assign parent or workflow provenance. |
| T3 workflow | [`--key`](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/docs/user/workflows.md#L46-L60) deduplicates workflow starts. Within one run, a [failed turn can trigger another attempt](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/workflows/workflowAgent.ts#L366-L454) under a [new request key](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/workflows/workflowAgent.ts#L244-L269). A step that created its own thread can create another. [Step options](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/workflows/workflowAgent.ts#L71-L85) offer no single-attempt limit. |

T3’s [own test](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/workflows/Workflows.test.ts#L3443-L3468) shows two starts for one failed step. The [step record](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/apps/server/src/workflows/WorkflowStore.ts#L1478-L1489) updates the thread reference in place. The [public result](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/contracts/src/workflow.ts#L51-L102) reports an attempt count and one thread ID. Detecting replacement after dispatch is too late to prevent it.

Enabling the route requires a public T3 operation that preserves permission prompts, binds one authorized child to the exact environment and project, and recovers the original parent or workflow, task, child and result after a lost reply. Verify the same references and one child on two machines after link loss and Axiom restart. Record controller power loss separately. The earlier operator-driven trials below cover only [#6](https://github.com/SteoXX/Axiom/issues/6).

## Evidence and limits

| T3 / platform | Interface and operation | Status | Evidence and limit |
| --- | --- | --- | --- |
| 0.1.16 / Ubuntu 26.04.1 x64 | Host CLI inventory | Observed | `t3 environment list --json` returned `[]` with and without a running server. The [Italian desktop at 560 px](images/linked-it.png) showed the empty list after a keyboard check with the server running |
| 0.1.16 / Ubuntu x64 | Axiom target selection, denial and refresh | Simulated | [English at 1,152 px](images/linked-en.png) and [loss of reachability](images/linked-interrupted.png) use synthetic IDs. Reordering, missing or duplicate IDs and server loss caused no launch or send |
| 0.1.16 / all | Host CLI linked launch | Unsupported | [Host thread commands](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md#host-scripts-t3-thread) have no linked target selector. Axiom rejects linked execution |
| 0.1.16 / Ubuntu x64 → macOS 27.0.1 arm64 | Host CLI inventory and Axiom selection | Observed | One reachable ID, retained on link loss and restored on refresh. The CLI could list it even with the source server stopped |
| 0.1.16 / Ubuntu x64 → macOS arm64 | [T3 delegation](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/subagents.md), thread observation and notification | Observed | Codex, supervised child, reciprocal environment IDs, timed replies, Axiom exit and link recovery. See the trials below |
| 0.1.16 / Ubuntu x64 → macOS arm64 | Target file digest and permission limits | Partial | No digest returned. Supervised child withheld an action. Read-only and expired states were tested synthetically. Live grant revocation was not tested |
| 0.1.16 / all | OAuth MCP discovery, launch and observation | Untested | [Outside agents](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md) and [target contract](https://github.com/pingdotgg/t3code/blob/v0.1.16/packages/contracts/src/orchestratorMcp.ts) document this separate route. Axiom has no MCP adapter |
| 0.1.16 / Windows x64, macOS arm64 | Live inventory as controller | Untested | Native offline checks cannot verify a live link |
| Other versions / all | Axiom inventory | Unsupported | Exact version required |

### Two-host discovery

On [7c8af7a](https://github.com/SteoXX/Axiom/commit/7c8af7ac95ff9909c15a01ae113f8a212299216c) the Ubuntu x64 T3 0.1.16 desktop server answered the local project probe. T3 Connect was enabled. The desktop map showed two online machines and zero outgoing links. Axiom and the host CLI both showed an empty inventory.

A dedicated T3 parent in an empty, temporary Git project requested a link through T3. The parent reported a pending card while the CLI showed a completed turn and zero pending requests. Treat neither as a grant. The owner linked the machines in the T3 map. The source then showed one reachable outbound link with full access. Only Linux delegated work to the other machine.

Axiom selected that exact environment and displayed the T3 handoff. The source T3 parent reported the same ID, Darwin arm64, T3 0.1.16 and availability of Codex with `gpt-6.2-sol`. A separate launcher audit saw only read operations from Axiom. The operator used the public `t3 thread` CLI to drive the parent separately. T3 also woke the parent on child notifications. Axiom used neither an OAuth client nor a direct connection to the target.

The live selection was also checked with the launcher temporarily pointed at an empty T3 profile. The actual CLI could not reach a server for that profile. Axiom retained the ID, removed the handoff and did not ask for a list. Restoring the original profile and refreshing restored the same selection and guidance. This tests an unavailable service from the client's perspective. Neither running T3 service was stopped.

### Delegation and permissions

The owner registered a disposable Git project on the Mac and generated a random UUID file there. The expected SHA-256 stayed outside both agents' prompts. The file was absent on the source. An operator requested a single `delegate_task` from the source T3 parent, specifying a unique request ID, environment and target project, shared checkout, Codex `gpt-6.2-sol` and `approval-required`. The operator compared the reported remote child ID, task ID, environment and project with the initial receipt. The project ID matched the owner's independent registration receipt. The target project went from zero threads to one. The local test project retained only its original parent.

| UTC on 2026-12-16 | Result | Interpretation |
| --- | --- | --- |
| 17:08:22–17:09:36 | The remote command ran after an approval request. T3 reported Darwin arm64, macOS 27.0.1. The source parent woke and returned `missing` | A combined file and format check could not distinguish the reason. No digest available for comparison |
| 17:11:29–17:11:33 | After inspecting the original task, a single `t3_thread_send` asked the same child to checksum the specific test file. The child required direct authorization and ended without running that command | A completed turn did not prove completion of the task. No automatic retry or fallback |

### Axiom exit

With both T3 hosts running, the operator requested one independent supervised child in the same project. At 17:15:31 UTC the source parent was waiting with a remote receipt. After checking that receipt, the operator closed Axiom at 17:15:32 (exit 0). The Mac returned two UTC readings, 17:15:32 and 17:16:17, and Darwin arm64. T3 woke the parent, which completed at 17:16:43 while Axiom was still closed. The task, environment, project and child matched the receipt. The target count went from one to two, with one intentional new child. After reopening, Axiom required an explicit selection. The ID and handoff matched the earlier snapshot. The result was recovered in T3 only.

### Real link interruption

A third supervised delegation to the same project was running at 17:18:26 UTC. The owner disconnected the target from the network and left T3 running. Inventory probes starting at 17:18:40 through 17:19:31 reported the original ID unreachable. Axiom showed **Delega non disponibile**, retained the selected ID and suppressed handoff instructions. The only source test thread was the waiting parent.

The probe starting at 17:19:37 reported the same ID reachable. Refresh restored the original inspector. The Mac returned Darwin arm64 and command timestamps 17:18:53 and 17:19:43. The reported interval overlaps the outage. It does not show that an offline model can start a new turn. The parent woke at 17:19:51 and completed at 17:20:12. The receipt matched the task, project, environment and child. Target thread count went from two to three. No replacement was launched.

Times are host readings and may include clock skew. Tool results from the remote side were reported through the T3 parent. The source checks compared these with CLI receipts, snapshots and counts. No private T3 state was read.

### Connected identity check

For a separate two-way check with Axiom open and both machines connected, the parent recorded the source ID and requested one new supervised child in the target project. The child was asked to call `t3_environment_links` on its own host and return its own ID and single peer ID. The task text omitted expected values. In the returned result, the child's own ID matched Axiom's selected ID and differed from the source. Its reachable peer matched the source ID from the receipt. The result matched the original task and child. Thread count rose from three to four. This is live T3 identity evidence, independent of the unsuccessful file check. An ordinary deployment needs only a one-way link.

### Source T3 shutdown

The Linux background unit was installed but inactive. T3 Desktop owned the local server. After T3 acknowledged a fifth child, the owner quit T3 Desktop on Linux, leaving the Mac online. The source thread command reported no running server between 17:23:03 and 17:23:58 UTC. During that gap `t3 environment list --json` still reported the Mac reachable. Axiom's separate server probe suppressed the handoff and preserved the selected ID. At 17:24:01 the original parent was readable again. Refresh restored guidance for the same ID.

The original child run started at 17:22:41. The parent still showed waiting more than a minute after restart. The operator requested a read-only check of the original task and thread. The approval record was updated as completed at 17:24:29. Its opening time was unavailable. The command ran from 17:24:29 to 17:25:14 and returned Darwin arm64. The child finished at 17:25:17. This proves recovery of the original run. It does not show command progress while the server was down or establish the cause of the delay. The target count went from four to five. All five child and task IDs were distinct. The source project still had one parent and its Git checkout was clean.

### What can continue

A previously accepted command can run on a powered target after Axiom exits or during a temporary link outage. In these trials T3 owned the child and returned its result. No automatic redirection was observed. A disconnected Axiom cannot issue decisions. If the controller computer is off, Axiom scheduling, local approvals, new dispatch and source-side reconciliation must wait. A target-owned operation may continue within its permissions and connectivity. Physical power loss, a stopped target service and delivery to a powered-off source remain unverified. Inspect the original references after recovery before making any decision. Do not rely on automatic resumption.

## Reproduce the offline controls

Run `cargo test --locked -p axiom-infrastructure --test planning linked_routes` for fresh and restored schedules. Expect zero attempts, operations or active leases for a linked task, a linked repository grant, a linked catalog registration or mismatched repository IDs. Restore the original local graph and expect its first reservation. Run `cargo test --locked -p axiom-infrastructure --test planning restored_linked_lease` for an existing reservation and a running synthetic worker. Reopening with unsupported bindings must preserve the reservation, skip provider calls for that operation and allow an unrelated project to run and reconnect. If a running task loses its scopes, a second run for the same project must remain queued with a file conflict and zero attempts.

Run `cargo test --locked -p axiom-providers linked`, `cargo test --locked -p axiom-desktop` and the [desktop smoke test](TESTING.md#native-ci). The [synthetic transcript](../crates/providers/tests/fixtures/links-0.1.16.json) permits only version, help, nil-project server check and link listing. An unexpected command fails the test. The direct case exercises the shared local adapter gate. Concrete direct providers await M9.

With a disposable launcher, count every operation. Use Tab and Enter to select **Linked environments**, then **Check links** and one ID. Change language and recheck after loss of the server, denial, a read-only link, expiry, an empty list, an ID collision and a reordered recovery. Expect the same selected ID, the automatic dispatch limitation in both languages, no stale handoff instructions during failure, and zero local starts, sends, direct adapter acquisitions or linked launches. Missing CLI must leave the page unavailable. Only returning to **Local project** restores local controls.

Return the exact synthetic diagnostic `Permission denied` during the server probe or listing. Expect access guidance in English and Italian. Compare a timeout, invalid JSON, unrecognized command help and a confirmed stopped server. Only the last should prompt startup. With a waiting local question, draft an answer, switch to linked mode and check that the project and phase remain visible without the draft. Return to the local view and verify the draft is intact. Rechecking the question must clear it and disable submission.

## Owner runbook for two real machines

1. Record the Axiom SHA, both OS and T3 versions, provider, model, grant and billing limits. Prefer isolated T3 profiles. Use disposable projects. T3 may run with full access. Confirm authorization for each trial, no paid fallback and no load balancing. In the source T3 app use [Settings → Environments → Linked environments](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/remote-access.md#link-another-environment). Check the outbound link and target grant in T3. On the map, drag the source machine's **+** to the target. A client connection alone does not establish an agent link.
2. On the target only, place a fresh random value in an untracked test file outside any shared or synced checkout. Keep its expected value out of the prompt, parent environment and repository. Record its digest privately. Verify the source cannot read that file locally.
3. With Axiom open and T3 connected, select the exact environment ID from **Check links**. Match it against T3 and confirm the target project ID. Start a dedicated parent **in T3**. Request one `delegate_task` with explicit `target.environmentId`, `target.projectId` and a fresh `clientRequestId`. For a reciprocal identity check on an existing two-way link, ask the child for its own environment ID and its peer ID via `t3_environment_links`. Compare both to the source inventory and parent receipt. For a separate fixture check, ask the child to return only the SHA-256 of the test file. Require it to stop on mismatch or failure. Inspect the actual tool arguments, approvals, parent task and child thread on the target. For the fixture check compare the result with the private digest. Expect one target child and zero local substitutes.
4. For negative controls remove T3 availability and separately use a read-only or revoked grant. Recheck in Axiom. Verify zero dispatches against both T3 histories and the launcher record. Check denial in T3 without raising access. If any result or identity is uncertain, inspect the original task and thread before proceeding. Never resubmit to resolve uncertainty.

### Interruption trials

Use a fresh authorized task for each row. For example, request a supervised child to run `date -u && sleep 45 && uname -sm && date -u` on the Mac. Interrupt after T3 acknowledges the child and before completion. Record UTC times, child state on the target, approval waits, returned result, parent notification and execution counts before, during and after recovery. Keep private references for the original environment, project, parent, task, child and run. Reopen those same references in T3. Recheck the same ID in Axiom, reselecting it after a desktop restart. A missing reference stays unresolved. Do not launch a replacement.

| Change only this condition | What to observe | Live result |
| --- | --- | --- |
| Quit Axiom, leave T3 services running | Child progress, pending decisions and notification without the client | Timed command and parent notification completed |
| Disconnect the T3 client while its server stays up | Whether the child finishes and which input waits for reconnect | Untested |
| Interrupt the T3 link, then restore it | Target progress and delayed delivery to the original parent | Same child recovered, no duplicate |
| Stop the source T3 service | Compare target history with what the restarted source can recover | Desktop-hosted server stopped. Original child recovered after startup |
| Power down the controller | Observe independently on the target, then compare after boot | Untested |
| Stop the target T3 service, then separately power down the target | Check interruption, loss or recovery of the original run in each trial | Untested |

Closing the last T3 desktop window can stop its server. Verify service state independently for each trial. Publish only redacted aliases, counts, timings, match results and limitations tied to the candidate SHA. Remove the disposable fixture and revoke temporary grants in T3.

### Separate external client check

Only with explicit OAuth consent, use T3's **Use T3 Code in another app (MCP)** flow. Check the granted tools and permissions. Read-only permits inspection. Launch needs a write-capable grant and remains bounded by link access and applicable policy. List with `t3_environment_links`, verify the exact ID with `t3_environment_read` and inspect `orchestrator_capabilities` there. Pass `environmentId` explicitly on every targeted call. Omission selects the connected server. Use the target's `projectId` and a unique `clientRequestId` for one authorized `t3_thread_launch`, then follow its original thread and run with `t3_thread_read` and `t3_thread_wait`. A timeout leaves completion unknown. Record this as a separate launch. Only agents inside T3 can call `delegate_task`.
