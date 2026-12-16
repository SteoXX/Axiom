# Provider integration contract

## Two routes

| Route | Local target | Linked target | First qualification |
| --- | --- | --- | --- |
| T3 Code | Supported after live validation | Exclusive route, using T3-linked environments | M1 |
| Codex App Server | Planned | Reject | M9 |
| Claude Agent SDK via local bridge | Planned | Reject | M9 |
| Google Antigravity for Gemini models | Planned | Reject | M9 |

These are implementation targets. No live support is certified by this document. The application must keep working in direct local mode without T3 once M9 ships.

## Adapter boundary

Expose discovery, capabilities, start, observe, submit input, inspect, request stop, resume if supported, and usage. Distinguish unavailable, denied, interrupted, pending input, uncertain and completed results. The engine owns retries and publication. Record exact adapter and executable versions, provider instance, model, target and thread references.

A route request contains an execution target independently of model selection. A local harness calling a cloud model is still local execution. A linked environment runs the agent process on another computer and always requires T3.

## Local discovery

The desktop runs read-only checks on launch and **Check again**. It works offline when T3 is missing. Follow the [T3 installation guide](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/install.md#the-t3-command) to enable the CLI. Set `AXIOM_T3_PATH` to an absolute launcher path to override discovery. A missing or invalid override fails without fallback. Correct or remove the override and restart Axiom. Otherwise Axiom checks absolute PATH entries in order and then the user's `.local/bin`. It looks for `t3.exe` and `t3.cmd` on Windows and `t3` on macOS and Linux, skipping files without execute bits.

Run `cargo run --locked -p axiom-providers --example discover` to print the same report without a desktop. For live qualification use a disposable profile with `T3CODE_HOME` pointing to an empty directory. Check once with no server, then again with the same profile running `t3 serve --host 127.0.0.1` from a disposable directory. No login, project creation, workflow or model call is required.

The [adapter](../crates/providers/src/lib.rs) requires a recognizable `t3 v<semver>` version. It reads [command help](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/cli.md) for subcommands, `--json` and `--wait` because this version has no structured capability manifest. A cold npm launcher has up to 15 seconds to report its version. Each subsequent probe gets five seconds. Each stream is capped at 64 KiB. Axiom sets `DO_NOT_TRACK=1` for probes and uses a Unix process group or Windows job to stop launcher children on timeout, excess output or cancellation. JSON stays in memory during parsing. Unknown fields do not affect decisions or appear in the report. Raw output and paths are excluded from diagnostics.

**Supported** means the CLI advertises the required structured control. **Unsupported** means an operation is absent or outside this adapter. **Unverified** means the evidence is insufficient. The [engine contract](../crates/engine/src/provider.rs) rejects both unsupported and unverified operations before dispatch. Syntax support grants no session, provider or linked-machine authorization.

### Evidence for [#4](https://github.com/SteoXX/Axiom/issues/4)

The live checks below used Ubuntu x64 with npm `t3@0.1.16` and an isolated profile. Versioned [synthetic transcripts](../crates/providers/tests/fixtures/t3-0.1.16.json) also exercise unexpected fields, incomplete responses, missing controls and unknown diagnostics. Native CI checks the launcher fixture and offline shell on all three platforms. Live T3 on Windows and macOS remains untested.

| Observation | Evidence | Limit |
| --- | --- | --- |
| Missing CLI | [English](images/shell-en.png) and [Italian](images/shell-it.png) shell, [200% scale with focus restored](images/shell-it-200.png) and native smoke | No installation required |
| Installed CLI | `--version` returned `t3 v0.1.16`. `status --json` returned structured service settings | Settings do not prove connectivity |
| Local server | `thread list --project 00000000-0000-0000-0000-000000000000 --json` distinguished no server from an unmatched project on a running server | The nil ID avoids listing a real project's threads. Only the two observed v0.1.16 diagnostics and an empty JSON array are recognized. Other versions skip this probe |
| Thread controls | [CLI help](images/discovery-en.png) advertises JSON for start, send, show, list and configure, plus wait for start and send | No thread launched or modified. See [#5](https://github.com/SteoXX/Axiom/issues/5) |
| Provider readiness | Unverified with and without a server | This CLI exposes no provider health check. Verify the provider in T3 Code |
| Stop, resume, usage, linked execution | Unsupported by this adapter and rejected before dispatch | Other T3 interfaces remain untested. Linked work requires connected T3 under [ADR 002](adr/002-t3-only-remote.md) and [#6](https://github.com/SteoXX/Axiom/issues/6) |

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
