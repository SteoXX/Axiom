# Projects and planning qualification

On December 17, 2026 the Linux x86_64 desktop was exercised with isolated SQLite profiles, disposable Git repositories and a dedicated local T3 Code 0.1.16 profile. Each planning turn used the existing Codex CLI 0.178.0 account. Billing, remaining quota and cost were unavailable. No paid fallback, remote runner or publication was used.

## Project isolation and migration

Northstar held a Python API and desktop checkout. Orchard held a handbook checkout. The two projects used Autonomous and Supervised mode respectively. A user preference, project settings and a single-run attempt override were saved separately. A profile ceiling of four reduced Northstar's six requested global agents to four. The [settings view](images/settings-en.png) shows the winning source. A planning filter persisted after restart while the second project's [history](images/history-it.png) remained unfiltered.

The [new request](images/nav-request-en.png) retained brief, criteria, conventions and repository selection across project switches. English and Italian distinguished [inaccessible Git metadata from a missing checkout](images/nav-fail-it.png). After restoring the directory and permissions, Refresh showed both repositories again. Removing a third synthetic project preserved the checkout HEAD, tracked file and untracked sentinel. Drafts are scoped to one desktop session.

| Check | Evidence | Result |
| --- | --- | --- |
| Original clarification | Real v4 → v9 desktop startup | Three journal entries retained byte for byte and the old run remained unassigned |
| Frozen M2 schema | Offline SQLite v4, simulated lost answer and publication receipts | Original rows, approval, evidence, worktree sentinels and blocked recovery survived reopening |
| Identifier conflicts | Offline v6 with an ID reused across requests and another shared by workflows | Separate history, recoverable operations and successful next append |
| Local implementation | Live T3 worker in an isolated checkout with no Git remote | Unexpected bytecode invalidated the first check. A new request with bytecode disabled passed on a detached verification checkout |
| Closed profiles | Real v6 → v7 → v8 → v9 implementation journal | All 22 feature records retained byte for byte. Six indexed evidence snapshots remained unchanged and neither historical run acquired a project |
| Two-project profile | v7 → v8 → v9 desktop startup | Original project, request, planning, settings and filter rows retained. Integrity and foreign key checks passed |

The [migration tests](../crates/infrastructure/tests/m2_upgrade.rs) and [history tests](../crates/infrastructure/tests/history.rs) use synthetic fixtures. Live answers and private T3 data are excluded. In an earlier interrupted trial the original T3 thread reported two turns on restart. The planner refused to attribute that output to the original request. The successful cases below used distinct requests.

## Real plans and decisions

The first end-to-end desktop trial used source revision `f3978ca8fb48cdd7ee4fa1176d90e6513eaa4ae4`. Original T3 thread inspection showed exactly one completed turn for each of the four operations below. All three source checkouts stayed clean. The evidence describes planning only. No task in these plans has run.

| Operation | Model | Observation |
| --- | --- | --- |
| Trim surrounding spaces without changing internal spaces | Sol Medium | One task, accepted by default policy |
| Add a stock filter to the shared catalog | Astra High | Four tasks across two repositories, approval required |
| Choose a spelling for the handbook | Sol Medium | Two alternatives, with an explicit recommendation |
| Continue after selecting British English | Sol Medium | One [revised task](images/plan-clarified-en.png), awaiting Supervised confirmation. Decline persisted on restart |

The stock filter brief specified the shared contract, independent API and desktop changes, and an integrated check. The model chose the following graph.

| Task | Prerequisites | Scope and intended result |
| --- | --- | --- |
| 1 · Extend the shared catalog query contract | None | Add an optional Boolean field to the API schema |
| 2 · Implement API stock filtering | 1 | Filter only when the query requests it |
| 3 · Add the desktop in-stock checkbox | 1 | Start unchecked and send the selected state |
| 4 · Integrate and verify the catalog search journey | 2 and 3 | Verify that checking the box hides sold-out items |

![The original desktop plan and task inspector](images/plan-review-en.png)

After approving v1, making task 3 depend on task 4 produced a cycle. The editor rejected it and retained the approved revision. Adding task 2 as a prerequisite of task 3 created v2. Only tasks 3 and 4 lost approval. Removing that dependency and editing the title created v3. A separate approval of v3 survived a restart with the same settings. The two unaffected tasks retained their original approval revision. The offline test suite separately checks selective invalidation of simulated candidate evidence.

A separate [visual choice](images/decision-en.png) used a date filter. Two windows submitted competing answers. Only the first answer and its note were persisted. The [stale window](images/stale-answer.png) identified the duplicate. Native T3 prompt handoff has fixture coverage only. The local clarification protocol is separate.

The [compact Italian list](images/plan-list-it.png) and [keyboard focus at 200% GTK scale](images/plan-focus-it.png) were captured on `1e180c75a31b72af028a6164e7a8861b85270ad2` after reopening the approved plan. The keyboard check used Tab, Enter, arrow keys and End with GTK animations disabled. Windows and macOS rely on native CI smoke checks. Manual interaction checks used WebKitGTK under Xvfb.

## Answering a task question

A second stock filter trial on `abde07bea55e4ea32d51f1fd5dc3a9c023d5b137` granted writes to `schema` and `api` in the API repository and to `desktop` and `journey` in Desktop. Switching to Orchard during the launch and returning to Northstar exposed the original run. Inspection recovered the four-task graph after the local T3 service restarted. The [task question](images/plan-inbox-en.png) appeared with the reason, original task and plan revision. Saving the compatibility requirement cleared the waiting badge without launching a turn.

The first continuation exceeded 8 KiB. No revision 2 thread existed and the saved answer survived a restart. On `3199e5247abfec4c9e657d65d2fff76cce3bc791`, an explicitly authorized 9,133-byte continuation produced a [revised plan](images/plan-updated-en.png). It retained the four task IDs, required approval and included a regression check for clients that omit the new field. Each revision had exactly one completed Astra High turn. All three source checkouts remained clean. An offline test separately exercises a 14-task response whose combined report exceeds 64 KiB.

On a separate offline copy of the approved profile, changing a registered verification command made the original plan [read-only](images/plan-stale-en.png). The old approval could no longer authorize work.

## Repeat the checks

Follow the [navigation](TESTING.md#project-navigation), [settings](TESTING.md#project-history-and-settings), [decision](TESTING.md#decisions) and [plan review](TESTING.md#plan-review) procedures. Use new disposable profiles and authorized local projects. Never replay a launch or publication from a copied profile. The final review receipts on the issue pull requests record the tested commit IDs, platform matrix and remaining limitations.
