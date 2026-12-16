# Qualifying a linked T3 environment

[Issue #6](https://github.com/SteoXX/Axiom/issues/6) remains **blocked**. No second machine, linked environment or authorized external MCP session was available. Axiom can check links and guide an operator to T3. It cannot dispatch or reconcile linked threads. [ADR 002](adr/002-t3-only-remote.md) assigns those operations to T3.

## Evidence and limits

| T3 / platform | Interface and operation | Status | Evidence and limit |
| --- | --- | --- | --- |
| 0.1.16 / Ubuntu 26.04.1 x64 | Host CLI inventory | Observed | `t3 environment list --json` returned `[]` with and without a running server. The [Italian desktop at 560 px](images/linked-it.png) showed the empty list after a keyboard check with the server running |
| 0.1.16 / Ubuntu x64 | Axiom target selection, denial and refresh | Simulated | [English at 1,152 px](images/linked-en.png) and [loss of reachability](images/linked-interrupted.png) use synthetic IDs. Reordering, missing or duplicate IDs and server loss caused no launch or send |
| 0.1.16 / all | Host CLI linked launch | Unsupported | [Host thread commands](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md#host-scripts-t3-thread) have no linked target selector. Axiom rejects linked execution |
| 0.1.16 / all | In-thread delegation, approvals, result and reconnect | Blocked | [T3 delegation](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/subagents.md) documents a child on the linked host and parent notification. Neither was observed |
| 0.1.16 / all | OAuth MCP discovery, launch and observation | Untested | [Outside agents](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md) and [target contract](https://github.com/pingdotgg/t3code/blob/v0.1.16/packages/contracts/src/orchestratorMcp.ts) document this separate route. Axiom has no MCP adapter |
| 0.1.16 / Windows x64, macOS arm64 | Live inventory | Untested | Native offline checks cannot verify a live link |
| Other versions / all | Axiom inventory | Unsupported | Exact version required |

## Reproduce the offline controls

Run `cargo test --locked -p axiom-providers linked`, `cargo test --locked -p axiom-desktop` and the [desktop smoke test](TESTING.md#native-ci). The [synthetic transcript](../crates/providers/tests/fixtures/links-0.1.16.json) permits only version, help, nil-project server check and link listing. An unexpected command fails the test. The direct case exercises the shared local adapter gate. Concrete direct providers await M9.

With a disposable launcher, count every operation. Use Tab and Enter to select **Linked environments**, then **Check links** and one ID. Change language and recheck after loss of the server, denial, a read-only link, expiry, an empty list, an ID collision and a reordered recovery. Expect the same selected ID, no stale handoff instructions during failure, and zero local starts, sends, direct adapter acquisitions or linked launches. Missing CLI must leave the page unavailable. Only returning to **Local project** restores local controls.

Return the exact synthetic diagnostic `Permission denied` during the server probe or listing. Expect access guidance in English and Italian. Compare a timeout, invalid JSON, unrecognized command help and a confirmed stopped server. Only the last should prompt startup. With a waiting local question, draft an answer, switch to linked mode and check that the project and phase remain visible without the draft. Return to the local view and verify the draft is intact. Rechecking the question must clear it and disable submission.

## Owner runbook for two real machines

1. Record the Axiom SHA, both OS and T3 versions, provider, model, grant and billing limits. Use isolated T3 profiles and disposable projects. T3 may run with full access. Confirm authorization for each trial, no paid fallback and no load balancing. In the source T3 app use [Settings → Environments → Linked environments](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/remote-access.md#link-another-environment). Check the one-way link and target grant in T3. A client connection alone does not establish an agent link.
2. On the target only, place a fresh random value in an untracked test file outside any shared or synced checkout. Keep its expected value out of the prompt, parent environment and repository. Record its digest privately. Verify the source cannot read that file locally.
3. With Axiom open and T3 connected, select the exact environment ID from **Check links**. Match it against T3 and confirm the target project ID. Start a dedicated parent **in T3**. Request one `delegate_task` with explicit `target.environmentId`, `target.projectId` and a fresh `clientRequestId`. Ask the child to read only the test file and return its value. Require it to stop on mismatch or failure. Inspect the actual tool arguments, approvals, parent task and child thread on the target. Verify the result returned to the parent matches the private digest. Expect one target child and zero local substitutes.
4. For negative controls remove T3 availability and separately use a read-only or revoked grant. Recheck in Axiom. Verify zero dispatches against both T3 histories and the launcher record. Check denial in T3 without raising access. If any result or identity is uncertain, inspect the original task and thread before proceeding. Never resubmit to resolve uncertainty.

### Interruption trials

Use a fresh authorized task for each row. Interrupt after T3 acknowledges the child and before completion. Record UTC times, child state on the target, approval waits, returned result, parent notification and execution counts before, during and after recovery. Keep private references for the original environment, project, parent, task, child and run. Reopen those same references in T3. Recheck the same ID in Axiom, reselecting it after a desktop restart. A missing reference stays unresolved. Do not launch a replacement.

| Change only this condition | What to observe | Live result |
| --- | --- | --- |
| Quit Axiom, leave T3 services running | Child progress, pending decisions and notification without the client | Blocked |
| Disconnect the T3 client while its server stays up | Whether the child finishes and which input waits for reconnect | Blocked |
| Interrupt the T3 link, then restore it | Target progress and delayed delivery to the original parent | Blocked |
| Stop the source T3 service | Compare target history with what the restarted source can recover | Blocked |
| Power down the controller | Observe independently on the target, then compare after boot | Blocked |
| Stop the target T3 service, then separately power down the target | Check interruption, loss or recovery of the original run in each trial | Blocked |

Closing the last T3 desktop window can stop its server. Verify service state independently for each trial. Publish only redacted aliases, counts, timings, match results and limitations tied to the candidate SHA. Remove the disposable fixture and revoke temporary grants in T3.

### Separate external client check

Only with explicit OAuth consent, use T3's **Use T3 Code in another app (MCP)** flow. Check the granted tools and permissions. Read-only permits inspection. Launch needs a write-capable grant and remains bounded by link access and applicable policy. List with `t3_environment_links`, verify the exact ID with `t3_environment_read` and inspect `orchestrator_capabilities` there. Pass `environmentId` explicitly on every targeted call. Omission selects the connected server. Use the target's `projectId` and a unique `clientRequestId` for one authorized `t3_thread_launch`, then follow its original thread and run with `t3_thread_read` and `t3_thread_wait`. A timeout leaves completion unknown. Record this as a separate launch. Only agents inside T3 can call `delegate_task`.
