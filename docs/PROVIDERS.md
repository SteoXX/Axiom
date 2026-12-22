# Provider integration contract

New live tests follow the [qualification policy](TESTING.md#live-qualification-budget), including the exact role, model, effort and shared counter. Capability examples and historical receipts below do not authorize a new launch.

## Active route and deferred adapters

| Route | Local target | Linked target | First qualification |
| --- | --- | --- | --- |
| T3 Code | Supported after live validation | Exclusive route, using T3-linked environments | M1 |
| Codex App Server | On hold | Reject | M9 |
| Claude Agent SDK via local bridge | On hold | Reject | M9 |
| Google Antigravity for Gemini models | On hold | Reject | M9 |

See the [local clarification matrix](#clarification-evidence) for the scope of live checks. Under [ADR 023](adr/023-functional.md), all provider access and AI turns require T3 Code until M9 is explicitly resumed. Keep the adapter interfaces. Never fall back to a direct provider. Local deterministic checks need no T3 installation.

## Adapter boundary

Expose discovery, capabilities, start, observe, submit input, inspect, request stop, resume if supported, and usage. Distinguish unavailable, denied, interrupted, pending input, uncertain and completed results. The engine owns retries and publication. Record exact adapter and executable versions, provider instance, model, target and thread references.

A route request contains an execution target independently of model selection. A local harness calling a cloud model is still local execution. A linked environment runs the agent process on another computer and always requires T3.

## Local discovery

The desktop runs read-only checks on launch and **Check again**. It works offline when T3 is missing. Follow the [T3 installation guide](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/install.md#the-t3-command) to enable the CLI. Set `AXIOM_T3_PATH` to an absolute launcher path to override discovery. A missing or invalid override fails without fallback. Correct or remove the override and restart Axiom. Otherwise Axiom checks absolute PATH entries in order and then the user's `.local/bin`. It looks for `t3.exe` and `t3.cmd` on Windows and `t3` on macOS and Linux, skipping files without execute bits.

Run `cargo run --locked -p axiom-providers --example discover` to print the same report without a desktop. For live qualification use a disposable profile with `T3CODE_HOME` pointing to an empty directory. Check once with no server, then again with the same profile running `t3 serve --host 127.0.0.1` from a disposable directory. No login, project creation, workflow or model call is required.

The [adapter](../crates/providers/src/lib.rs) requires a recognizable `t3 v<semver>` version. It reads [command help](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/cli.md) for subcommands, `--json` and `--wait` because this version has no structured capability manifest. A cold npm launcher has up to 15 seconds to report its version. Each subsequent probe gets five seconds. Each stream is capped at 64 KiB. Axiom sets `DO_NOT_TRACK=1` for probes and uses a Unix process group or Windows job to stop launcher children on timeout, excess output or cancellation. JSON stays in memory during parsing. Unknown fields do not affect decisions or appear in the report. Raw output and paths are excluded from diagnostics.

**Supported** means the CLI advertises the required structured control. **Unsupported** means an operation is absent or outside this adapter. **Unverified** means the evidence is insufficient. The [engine contract](../crates/engine/src/provider.rs) rejects both unsupported and unverified operations before dispatch. Syntax support grants no session, provider or linked-machine authorization.

### Installed desktop setup

Open **Overview** with no selected project, or **Settings → Setup and diagnostics** at any time. Use Tab to move through the checks, Enter or Space to open **Connect T3 Code**, and **Check again** after a change. The language switch preserves the current view. An offline project can hold drafts and saved commands. Local repository checks also require Git. The local engine checks the numeric Git version, CLI version, service reachability and worker receipt independently. Its environment stays fixed while the engine runs. Closing the window alone keeps that environment. After changing PATH or an override, use **Settings → Quit Axiom**, wait for the engine to drain and reopen the desktop. Review any unfinished work before resuming starts. An incompatible owner must be stopped from its original application.

The service check grants no authority to run a task. Confirm your subscription, available models and quota in T3 Code. Axiom cannot attest provider authentication, billing or remaining allowance from the public 0.1.16 CLI. A linked environment is a handoff to T3 only. This build cannot dispatch linked turns or substitute a local runner.

### Dedicated Linux service

For a **new, isolated workspace** only, choose a private, empty T3 home outside the usual T3 data and Axiom profile. Never switch profiles to retry outstanding work. The engine uses the same dedicated home for discovery, execution and recovery. Keep the same environment on each launch. Axiom deliberately does not rewrite a normal T3 profile or silently switch an existing workspace. The following example uses the installed Linux command and an unused directory.

```sh
T3CODE_HOME="$HOME/.axiom-t3" axiom-desktop
```

Install any prerequisites separately. Use trusted T3 Code 0.1.16, Python 3.10 or later at `/usr/bin/python3`, Bubblewrap with temporary overlay support, Codex CLI 0.178.0 with an existing ChatGPT login and no existing `/etc/codex`. Do not remove a machine policy. The desktop embeds the [same policy launcher](../scripts/serve_workers.py) and [migration bytes](../crates/providers/tests/fixtures/t3-worker-0.1.16.json) as the manual procedure. A checkout and Rust are unnecessary. A reachable ordinary server on any OS cannot qualify project agents.

Choose **Connect T3 Code → Start dedicated T3 service** only when ready to authorize the localhost server. The action appears for an offline supported CLI with an explicit absolute home. Resume starts in Settings first if paused. The engine records the request, rechecks the CLI and refuses to adopt a running server. The launcher checks versions and existing login status without signing in. The process-specific policy disables delegation and MCP. It does not sandbox commands. The server may have full access to the machine. No agent turn is part of setup.

**Check again** reads the live policy and compares the startup identity, worker capacity and profile defaults. A missing or changed receipt blocks profiled work. Inspect the original process before retrying an unconfirmed start. An engine-owned service survives window closes and is stopped when the engine drains. An independently started service remains externally managed. Reopen with the same profile and explicitly start the service when needed. Never assume a provider turn stopped with the local process.

Offline coverage includes `cargo test --locked -p axiom-background --test process setup_` and on Linux `cargo test --locked -p axiom-providers --lib cli::service`. These use isolated fixtures. A live server, account, model catalog and platform support require separate qualification.

### Native Windows and macOS service

[ADR 032](adr/032-native-workers.md) separates private setup and original-session queries from profiled launches. A compatible administrator policy can qualify the owned process under the [native checks](m12e-native.md). Only T3 can execute a turn. Codex diagnostics read the installed CLI configuration and login mode. A running server, a model cache, a copied receipt or a process group alone cannot grant worker capacity. Axiom never installs a machine policy. Unmanaged workstations without the required file retain offline operation. See the [operating matrix](OPERATIONS.md#capabilities) for the limits of this candidate.

### Evidence for [#4](https://github.com/SteoXX/Axiom/issues/4)

The live checks below used Ubuntu x64 with npm `t3@0.1.16` and an isolated profile. Versioned [synthetic transcripts](../crates/providers/tests/fixtures/t3-0.1.16.json) also exercise unexpected fields, incomplete responses, missing controls and unknown diagnostics. Native CI checks the launcher fixture and offline shell on all three platforms. Live T3 on Windows and macOS remains untested.

| Observation | Evidence | Limit |
| --- | --- | --- |
| Missing CLI | [English](images/shell-en.png) and [Italian](images/shell-it.png) shell, [200% scale with focus restored](images/shell-it-200.png) and native smoke | No installation required |
| Installed CLI | `--version` returned `t3 v0.1.16`. `status --json` returned structured service settings | Settings do not prove connectivity |
| Local server | `thread list --project 00000000-0000-0000-0000-000000000000 --json` distinguished no server from an unmatched project on a running server | Use a launcher outside registered project trees because T3 also treats the nil ID as a relative path. Only the two observed v0.1.16 diagnostics and an empty JSON array are recognized. Other versions skip this probe |
| Thread controls | [CLI help](images/discovery-en.png) advertises JSON for start, send, show, list and configure, plus wait for start and send | No thread launched or modified. See [#5](https://github.com/SteoXX/Axiom/issues/5) |
| Provider readiness | Unverified with and without a server | This CLI exposes no provider health check. Verify the provider in T3 Code |
| Stop, resume, usage, linked execution | Unsupported by this adapter and rejected before dispatch | For live in-thread delegation see [linked evidence](LINKED.md). Linked work requires connected T3 under [ADR 002](adr/002-t3-only-remote.md) and [#6](https://github.com/SteoXX/Axiom/issues/6) |

## Planning selection

The desktop offers local Codex planning on `gpt-6.2-sol` with Medium or High effort and `gpt-6.3-astra` or `gpt-6.1-terra` with High effort. New drafts still start at Sol Medium. The [planning journal](adr/009-planning.md) stores the explicit pair. An answer retains that pair through restart and an authorized continuation. Workers and reviewers default to Sol Medium. A [profile copy](AGENTS.md#using-project-profiles) can request Terra High. The [qualification budget](TESTING.md#live-qualification-budget) applies only to tests.

Every new project plan with a profile snapshot requires the [dedicated local policy](TESTING.md#scheduled-workers), including built-ins at zero delegation depth. A missing policy blocks a new launch while inspection of existing threads remains available. For Sol High, Terra High and custom planning profiles, preflight also requires JSON support for `thread configure`. On inspection the [adapter](../crates/providers/src/threads/planning.rs) checks the original project, title, thread, turn, request, provider and model. T3 0.1.16 omits effort from `thread show`. A separate `thread configure THREAD --json` with no selection flags reads the current selection. Require instance `codex`, the exact selected model and exactly one matching `reasoningEffort` option. Missing or contradictory data leaves the operation unresolved. This confirms T3 configuration only. Provider execution, usage, quota and billing can remain unverified. Earlier profiles retain their original inspection requirements.

## Local clarification

The [desktop](../apps/desktop/src/canvas.rs) supports one active local clarification per profile. Use the [public host CLI](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md#host-scripts-t3-thread) on the computer running T3. The desktop requires version 0.1.16, a reachable server and JSON controls for list, start, show and send.

1. In T3, register an isolated disposable local project and check the `codex` instance, model access and billing. Use an authorized account. The host CLI does not attest to the account or payment method. Axiom requests `gpt-6.2-sol` with medium reasoning effort and has no fallback. Both turns ask for text only and forbid tools and file edits in the prompt. **T3 may run with full access.** Prompt instructions do not enforce permissions.
2. Launch Axiom with an isolated [data directory](DOMAIN.md#m1-clarification-journal). Use a CLI launcher outside registered project trees. T3 may interpret an unrecognized project ID as a relative path. Before dispatch, Axiom requires `thread list --project ./<UUID> --json` to report no matching path, then requires `thread list --project <UUID> --json` to succeed with only matching project IDs. Keep the launcher directory and T3 project registrations unchanged during the check and launch. Enter the T3 project UUID and a short request with one missing decision. Select **Start thread**. Axiom passes the request on stdin with a unique marker. The first turn must finish with a single JSON `question` string. The waiting state belongs to Axiom.
3. Close and reopen Axiom with the same profile. Check the original thread and question reappear. Rechecking a thread clears any unsent answer. Enter a nonempty answer and select **Send answer**. The input limit for both turns is 4,096 UTF-8 bytes. The engine rechecks the run, question and pending work, reserves the answer revision, then sends one new message on that thread. The second turn must finish with a single JSON `result` string.
4. Reopen to check the result. The desktop reads T3 again. Only the references and phase are saved locally. If discovery fails, restore the original T3 service and select **Check again**.

Keep this thread exclusive to Axiom. The [CLI implementation](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/cli/thread.ts) can deliver a message to an outstanding native question. It has no atomic send conditioned on a turn or request ID. Axiom refuses a known pending request and directs you to T3. An external writer acting between inspection and submission can still change the destination turn. Unrelated or ambiguous responses cannot qualify as a result.

The local engine polls at two-second intervals for up to 30 clarification inspections, including after the requesting window disconnects. Reads time out after five seconds, start and send after 30 seconds. Each stream is limited to 64 KiB except for project history and planning reports. A plan inspection can read up to 512 KiB on stdout for the previous prompt, proposed tasks and JSON encoding. Larger or incomplete reports leave the original operation unresolved. Inspect that thread in T3 and avoid duplicate launches. Desktop planning accepts up to 16 KiB on stdin. [Indexed reviews](adr/026-review-context.md) admit a complete integrated packet within 128 KiB rendered and 256 KiB of serialized echo. Original 16 and 32 KiB prompts remain replayable. Earlier protocols, clarification and implementation retain the 8 KiB bound. The v0.1.16 CLI collects every page and offers no server-side title filter or cursor. Axiom caps project list output at 4 MiB and parses it off the UI executor. A larger history can block launch or recovery without a receipt. Inspect the original project in T3 if this happens. Axiom never acts on a partial list.

**Check thread** only reads the original thread, or finds a unique launch title within the project after a lost receipt. The matching user message must carry the original operation marker. The returned thread ID may be a bare UUID or an `mcp:`-prefixed UUID. Turn IDs remain opaque.

- A timeout, missing thread, malformed CLI report, conflicting active run or missing marker keeps the operation unresolved. If a command never reached T3 and no evidence appears, this preview cannot safely retry or abandon it.
- A verified inactive failed or interrupted turn ends the run. A completed turn with a matching assistant message but invalid protocol output also ends the run. Each reply must contain exactly one nonempty string under the expected key. Extra or duplicate fields fail validation.
- A model rejection allows a fresh user request only when the CLI reports the known rejection and the original project has no matching thread. No other model is selected automatically.

### Clarification evidence

The following matrix covers [#5](https://github.com/SteoXX/Axiom/issues/5). Support refers to the tested Axiom route. The [synthetic transcript](../crates/providers/tests/fixtures/clarification-0.1.16.json) and [offline recovery tests](../crates/infrastructure/tests/clarification.rs) exercise failure cases independently of live checks.

The first successful trial used [a9d6254](https://github.com/SteoXX/Axiom/commit/a9d6254926e2ad9a6417124141fe805ddfc0ccbb), Ubuntu 26.04.1 x64, WebKitGTK under Xvfb, T3 0.1.16 and Codex CLI 0.177.1. A previous trial at [56ebcca](https://github.com/SteoXX/Axiom/commit/56ebcca2196f87025dcd0522048950764f457435) requested a model absent from that provider and created no Axiom thread. One separate CLI probe established the pre-existing thread count.

| T3 version / OS | Operation | Public interface | Status | Evidence and limits |
| --- | --- | --- | --- | --- |
| 0.1.16 / Ubuntu x64 | Start and inspect a local thread | `thread start`, `thread show --json` | Supported | One new Axiom thread. The WebView displayed the question in Italian |
| 0.1.16 / Ubuntu x64 | Ask and answer once | `thread send`, `thread show --json` | Supported | Two distinct turns on the original thread, one request, one question, one answer and a result reflecting that answer. No pending requests |
| 0.1.16 / Ubuntu x64 | Check original thread after desktop exit | `thread show --json` | Supported | Closed Axiom, stopped T3 and reopened Axiom in English. Same ID, waiting state and dispatch disabled. Restarted T3 and recovered the original question via **Check again** |
| 0.1.16 / Ubuntu x64 | Lost receipts and ambiguous delivery | `thread list --project`, `thread show --json` | Unverified | Simulated loss after both effects. Restart after each and double Enter produced one start and one send. No live fault injection |
| 0.1.16 / all | Native questions and approvals | Host CLI | Unsupported | No question body or conditional answer in this route. Use T3 |
| 0.1.16 / all | Stop, resume, worktree ownership, usage and quota | Host CLI adapter | Unsupported | Axiom requests no worktree and does not infer billing, quota or cancellation |
| 0.1.16 / all | External MCP launch, wait, read and pending requests | [T3 MCP](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md) | Unverified | Documented separately. No MCP session exercised |
| 0.1.16 / all | Linked targets and reconnect | Host CLI adapter | Unsupported | Separate [linked qualification](https://github.com/SteoXX/Axiom/issues/6) through T3 only |
| 0.1.16 / Windows x64, macOS arm64 | Local clarification | Host CLI | Unverified | Offline native tests only |
| Other versions / all | Local clarification | Host CLI | Unsupported | Version gate before dispatch |

In the first successful trial the journal advanced through Launching → Asking → Waiting → Sending → Finishing → Completed. SQLite integrity passed. After a second desktop restart the completed result reappeared in Italian at 520 px with no new turn. The original window was 1,060 px wide. The disposable Git project remained clean and unchanged. A separate simulated WebView run also verified rapid keyboard input.

The final live run on [5c78cf0](https://github.com/SteoXX/Axiom/commit/5c78cf040872c09a9048d2295045c5efbd7f5284) used the same Ubuntu setup. The operator closed Axiom and stopped T3 while waiting, reopened offline, restarted T3 and used **Check again** in Italian at 1,060 px. One new authorized thread had two turns and exactly one answer marker. The result reflected the chosen value. A subsequent restart in English at 520 px restored the same thread ID and result. The journal recorded six transitions and passed its integrity check. Git remained clean.

## Linked environments

Use **Linked environments → Check links** to ask T3 to check its existing links. The [adapter](../crates/providers/src/linked.rs) rechecks CLI 0.1.16, JSON support and local server readiness before running `t3 environment list --json`. The [T3 summary](https://github.com/pingdotgg/t3code/blob/v0.1.16/packages/contracts/src/peerLink.ts) is reduced to an exact environment ID, status and access mode. Axiom accepts only canonical non-nil UUIDs and rejects an ambiguous or malformed list. Labels, URLs and errors from peers are discarded.

Only a confirmed offline server prompts the operator to start T3. The linked check reports permission denial, timeout, malformed output, unverified server state, unverified CLI support and known unsupported controls separately. A failed check discards the previous list and all handoff advice.

Choose an ID explicitly. A refresh keeps the selection by ID, even on failure. Switching to **Local project** or closing the window clears the selection. This view shows the last known local project and phase without local execution controls. An unsent local answer survives the view switch in memory for the same revision. Rechecking the thread still clears it. A reachable link with more than read-only access shows instructions for delegation inside T3. The snapshot grants no permissions and may go stale. Recheck identity, grants and project in T3. See the [evidence and owner runbook](LINKED.md) for the Ubuntu to macOS trials, permission limits and unverified cases.

## T3 integration spike

Use public interfaces only. Probe the installed version and features before selecting the integration.

- On the local T3 host, examine structured CLI output for thread creation, observations, questions and replies. Preserve unknown fields for diagnosis without logging sensitive payloads.
- Inspect the documented MCP operations for launching and following threads. Some actions, including delegated tasks, require an agent inside T3. Where necessary let a T3-managed thread or workflow perform the delegation.
- Resolve machine IDs and approvals through T3. If an operation is available only in the T3 UI, link there and wait for confirmation. Never simulate success.
- Check whether a workflow needs the optional Labs feature and which server owns it. Do not require Labs for unrelated local operations. Never schedule the same retry in two engines.
- Prove what survives loss of the desktop, the coordinating machine and the T3 host separately. Preserve the selected host across retries. A target that cannot be observed remains unresolved.

## Qualification record

For each OS and version capture local launch, structured events, stop, resume, approvals, worktree ownership, usage reporting, quota handling, original-session reconciliation and linked target behavior. Record each as verified, unsupported or untested with evidence. A public capability list does not qualify as a live test.

## Upstream references

- [T3 external clients](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/outside-agents.md) · [Delegation](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/subagents.md) · [Linked environments](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/remote-access.md) · [Workflows](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/workflows.md)
- [Codex App Server](https://developers.openai.com/codex/app-server/) · [Claude Agent SDK](https://code.claude.com/docs/en/agent-sdk/overview) · [Antigravity CLI](https://antigravity.google/docs/cli/headless/)

## Local feature checkout

For [#7](https://github.com/SteoXX/Axiom/issues/7), Axiom creates and retains the Git checkout. Use a fresh T3 0.1.16 profile with an absolute `T3CODE_HOME` shared by server and client, the built-in **local checkout** default and an authorized Codex subscription. Do not change project settings, move repositories or share the dedicated thread during a run. A Git worktree isolates files and the index. It does not sandbox commands. T3 can grant full access to the machine.

The [host CLI resolver](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/cli/thread.ts#L364-L494) can map an unregistered Git worktree to a sibling project. In a separate live probe, listing by an unregistered path returned the empty history of the registered sibling. A second registered sibling made a third path ambiguous. A native T3 launch with `--worktree <SHA> --branch <name>` created a checkout at a generated location. Both that route and explicit registration of an external checkout passed a branch, path and SHA probe and recovered the original threads after a server restart. Branch alone was rejected, as was an existing branch on the native route.

The [feature adapter](../crates/providers/src/threads/feature.rs) registers the absolute path with a unique title, requires the matching receipt, then addresses the fresh empty project by UUID. It never supplies either worktree flag. The [T3 defaults](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/mcp/toolkits/project/handlers.ts#L510-L530) matter. The CLI cannot force root mode or read the effective preference. Axiom checks `t3 policy show` for an unmanaged running server. It refuses a customized profile (ordinary profiles must have no `userdata/settings.json`) and a root `t3.json`, asks the worker to check the branch and base before editing, and refuses results from any additional T3 checkout. Keep the dedicated environment unchanged. Concurrent settings edits or a launcher redirecting the profile could create a second checkout before observation. Axiom cannot remove that checkout.

For [scheduled workers](TESTING.md#scheduled-workers), the dedicated profile launcher binds a finite local pool to the server PID and start time. T3 0.1.16 writes a migration file on restart with folded project settings, migrated provider display names and the default idle compaction mode. Only that exact generated file is accepted on the dedicated server. Any additional setting, altered byte or expired receipt fails qualification. No settings are copied to Axiom or changed.

A lost project registration receipt blocks launch. The CLI has no project lookup returning the UUID for an empty project. Never repeat the add based on an empty list. After a lost launch receipt, reattach only to a unique matching thread in that dedicated project. Require the exact branch, explicit null `worktreePath` (project root), launch marker, provider, model and one turn. Inspection requests the last 100 messages. Missing markers, pending approvals and oversized reports remain unresolved. Keep the T3 project and branch for inspection after checkout cleanup. No T3 project deletion is attempted.

### Live isolation check

The historical isolation example now inspects an existing operation only. With the original T3 environment available, run `cargo run --locked -p axiom-desktop --example isolation -- "$PROFILE"` to check the original working directory, branch and base SHA. A fresh profile cannot start a turn. Use the [offline fixture](TESTING.md#local-feature-isolation) for regression checks.

On Ubuntu x64 with T3 0.1.16, Codex CLI 0.178.0 and `gpt-6.2-sol` medium, the [engine qualification at 90f5254](https://github.com/SteoXX/Axiom/commit/90f5254469c55dcfca8a68bb669f0d8c2e2973d9) used fixture base `2f1f4efe81ac6ea64b42634dbf4473ea49ebfe14`. An earlier development build rejected an empty ancestor metadata directory before any intent. On the corrected revision, one turn produced one untracked receipt only in the assigned checkout. The command's physical path, branch and SHA matched Git. The original source and unrelated checkout had identical before and after snapshots including both index digests, staged and unstaged diffs, status and file digests. See the [issue](https://github.com/SteoXX/Axiom/issues/7) for final candidate checks. Live T3 on macOS and Windows remains untested.

A fresh worker grant carries the qualified server identity in memory and the admitted capacity in its lease. The worker rechecks both against the live receipt during preflight and immediately before dispatch. A changed instance or capacity rejects that start. Existing sessions remain bound to the original project, thread and turn. This check is local to the client. The T3 CLI offers no atomic conditional start, so keep the dedicated profile exclusive during dispatch.

A proven launch failure before creating the CLI process is a known rejection. Ambiguous process setup, a lost reply or an invalid launch receipt still requires reconciliation. Never infer absence from an empty listing alone after a possible dispatch.

## Usage observations

The qualified [T3 Code 0.1.16 host CLI](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/cli/thread.ts#L1212-L1328) returns thread state, role, run ID and message text through `thread show --json`. A read of `thread configure --json` without changes can verify model and reasoning selection. Existing routes that do not require this check leave the pair unknown. Configuration does not establish which model actually served a request. Axiom sends no new inspection just to fill a metric.

For clarification and standalone turns without a saved request, compare the existing unique marker or prefix and, for new turns, the exact prepared byte count. This does not prove equal contents of equal length. Keep conversation text out of those records. The explicit test flag `AXIOM_SIMULATED_T3=1` identifies scripted CLI responses. The separate automation marker describes who operated the desktop and cannot classify provider activity.

The [separate MCP read contract](https://github.com/pingdotgg/t3code/blob/v0.1.16/packages/contracts/src/orchestratorMcp.ts#L569-L614) includes recent run timestamps, an optional executed model and paged activity. The CLI omits those arrays. Neither read contract provides complete per-turn input, output, cached, reasoning and tool token counters. Internal provider projections and diagnostic traces are outside this adapter contract. The dedicated worker policy remains unchanged. [ADR 034](adr/034-turn-usage.md) describes the optional receipt boundary.
