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
