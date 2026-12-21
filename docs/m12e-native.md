# M12E · Native T3 worker compatibility

[Open P0 #89](https://github.com/SteoXX/Axiom/issues/89) · [Decision 030](adr/030-native-workers.md) · [Operating matrix](OPERATIONS.md#capabilities) · [Setup](m12b-setup.md)

## Scope and trust

This is a conditional native implementation. It authorizes zero qualification turns. T3 Code remains the sole AI middleware. M9 stays on hold. Local tools, discovery, private profile setup, service ownership, eligibility and permission to spend are independent. The packages bundle neither a provider nor credentials.

| Boundary | Required evidence | Failure behavior |
| --- | --- | --- |
| Save | New private sibling outside the profile, Git checkouts and provider homes. Create-only marker and record. Unix owner and mode or protected Windows user DACL. | Preserve existing files. Never adopt an occupied home. |
| Discover | Trusted absolute tools or PATH, versioned help, initialized home for data queries. Check static policy and model cache separately. | No server creation, login, canary turn or entitlement claim. |
| Start | Explicit action on a current revision, idle engine, unused home, bounded slots, account and policy below. | Keep setup and local work available. Never adopt or restart an unrelated process. |
| Qualify | Same home, owned live child, PID, UTC startup stamp, original owner and loopback origin, expected private settings and effective policy. | Lose native capacity on failure. A copied Linux receipt grants no native slots. |
| Plan, implement, review, fix or continue | Matching worker pool plus existing role, exact project, checkout, model, effort, consent, attempt, budget and automation rules. | Reject before dispatch if authority is incomplete. An unknown external result stays reserved. |
| Reconnect and recover | Reattach to the engine, inspect the original project, title, thread and run. A pending launch protects the original service. | Keep uncertain work visible. Never repeat a start or send to resolve uncertainty. |
| Stop | Current revision, original engine handle and no outstanding provider work. | Do not stop a process by a reported PID. Engine quit drains owned work. A lost reply requires inspection. |

## What Linux provides

The [Linux launcher](../scripts/serve_workers.py) refuses an existing system policy, binds the host root read-write, overlays a temporary /etc and mounts a read-only requirements file only for the process tree. The empty MCP allowlist constrains configured servers including T3 injection. Two mandatory multi-agent feature values and launch arguments constrain delegation. A linked login target is mounted read-only. The launcher also checks the existing ChatGPT login, versions and settings, serializes the home with flock, binds to 127.0.0.1 and records capacity with the actual T3 PID and startup timestamp. The engine owns its process group, lifetime pipe and parent-death mechanism. Default-home recovery uses a separate read-only root mount.

Bubblewrap supplies mount and lifetime mechanics. It provides no turn accounting, spend control, thread identity, network isolation or general sandbox for project commands here. SQLite reservations, approved routes, grants and original-session reconciliation supply those checks. This change leaves that qualified Linux path intact. Its historical empty allowlist alone does not establish that implicit Codex Apps tooling is absent. The native policy below also denies Apps and plugins. Qualify changes to the Linux policy separately before revising historical evidence.

## Native prerequisites

Use the standalone T3 Code 0.1.16 release and Codex CLI 0.178.0 with an existing ChatGPT sign-in. Use the native executable named codex.exe on Windows or codex on macOS. A Windows t3.cmd is accepted only in the official direct executable form. The launcher must itself own the reported server PID. npm wrappers with a separate child may fail this check. Use a local disk and a trusted, private parent directory. There is no dependency on Python, WSL, Docker, a virtual machine, a tunnel or another machine at runtime.

The only accepted system files are `C:\ProgramData\OpenAI\Codex\requirements.toml` on Windows and `/etc/codex/requirements.toml` on macOS. Axiom requires these exact bytes with LF or CRLF and a final newline. This describes the compatibility check. Do not remove or replace an existing policy to make it pass. A system policy affects other clients too. No Axiom installer or desktop action installs one.

```toml
[mcp_servers]
[features]
multi_agent=false
multi_agent_v2=false
apps=false
plugins=false
```

On Windows the OpenAI and Codex folders and file must be owned by SYSTEM or Administrators, with no write access for other principals. Reject reparse points, ambiguous names, multiple file links, unsupported ACLs and redirected policy sources. On macOS require the root-owned directory and regular single-link file without group or other write bits. No alternate GPO path, MDM-only policy, composite MCP source, changed formatting, managed T3 policy or additional setting is qualified by this version. Some safe configurations will be conservatively unavailable.

The private T3 profile contains a fixed existing Codex provider instance and explicit launch arguments. The trusted absolute selection avoids a login shell changing which Codex runs. Leave AXIOM_CODEX_PATH unset on these two platforms. A temporary override cannot be persisted. The first successful verification pins the resolved binary. Retain the same installation path for recovery. The existing Codex account store remains provider-managed. No linked auth file is accepted. No personal config is edited by Axiom. CLI-managed account refresh and local caches may still occur. Never share an Axiom worker home with another application.

Windows uses a [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) with suspended creation, assignment before resume and kill on close. A [protected DACL](https://learn.microsoft.com/en-us/windows/win32/secauthz/access-control-lists) is applied at creation. On macOS a guardian in the installed executable watches engine pipe EOF in a separate session. It retains the group leader through TERM and KILL before reaping the child. See [process groups](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/setpgid.2.html). This protects against engine exit. A descendant deliberately leaving the group or a simultaneous guardian crash is outside that guarantee. Neither mechanism restricts provider features. [App Sandbox](https://developer.apple.com/documentation/security/app-sandbox) changes resource access for the app and children. [SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice) manages installed helpers. Neither supplies a per-provider requirements layer. A persistent helper would change the consent and ownership boundary.

## Source and release comparison

Checked on 2026-12-21. Keep the qualified grammar and exact versions until versioned help, migrations, runtime identity, controls, recovery and interoperability have been requalified.

- [T3 0.1.16 adapter](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts#L1870-L1959) supplies t3-code and t3-code-direct at thread creation, after [launch arguments](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/provider/codexLaunchArgs.ts). An ordinary CLI override or private home alone cannot enforce an empty allowlist. [Managed T3 policy](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/managed-policy.md) controls T3 settings on GPO and managed Macs. It leaves underlying CLI policy to the provider. [T3 policy show](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/cli/policy.ts#L45-L68) describes the reported process, while the [thread command](https://github.com/pingdotgg/t3code/blob/v0.1.16/apps/server/src/cli/thread.ts#L269-L290) consumes an origin. Bind both records. A same-user file replacement between the check and the independent CLI read cannot be excluded.
- [T3 0.1.17](https://github.com/pingdotgg/t3code/releases/tag/v0.1.17) and [0.1.18 nightly](https://github.com/pingdotgg/t3code/blob/v0.1.18-nightly.20261221.6559/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts) still supply thread-time MCP settings. The newer adapter does not provide an atomic proof for Axiom to consume.
- [Codex managed configuration](https://developers.openai.com/codex/enterprise/managed-configuration/) and its [0.178 loader](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/config/src/loader/mod.rs#L811-L938) distinguish administrator requirements from editable preferences. CODEX_HOME, profiles, provider-specific homePath and process flags select defaults. Loader overrides are internal. Windows resolves ProgramData and can use a registry policy path. macOS also supports managed preferences. [Composition](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/config/src/requirements_layers/stack.rs) matters because a denial for one server alone cannot prove an empty list.
- [Codex Apps](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/core/src/mcp.rs#L544-L565) can register implicitly after the configured catalog is built. Native checks require both features disabled in administrator requirements and effective output. [Startup configuration](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server/src/startup_config.rs#L67-L103) prints a projection before app-server initialization. The [projection](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server-protocol/src/protocol/v2/config.rs#L416-L470) omits the MCP allowlist. Neither [0.179.0](https://github.com/openai/codex/releases/tag/rust-v0.179.0) nor [0.180.0 alpha 15](https://github.com/openai/codex/blob/rust-v0.180.0-alpha.15/codex-rs/config/src/loader/mod.rs) establishes the missing public process-scoped mandatory layer.

## Reproduction and remaining work

Use [native verification](TESTING.md#native-worker-verification) with isolated empty homes. The [policy parser](../crates/providers/src/cli/native/policy.rs) defines the exact argument vectors. The read-only commands are version, login status on explicit start, features list, app-server --print-startup-config and mcp get for a deliberately nonexistent command. No client connects to that command. Require only ChatGPT, the standard OpenAI provider and ChatGPT endpoint, no conflicting managed route and an effective denial attributed to the inspected file. No model or quota inference follows.

With the pinned Linux release binaries in an isolated network namespace and a disposable /etc overlay, an empty file left the canary enabled even when both multi-agent flags printed false. The complete file denied the canary with the exact source and projected all four mandatory false values. A separate offline T3 0.1.16 loopback process with a synthetic Codex executable reported its real PID, UTC timestamp and origin and preserved the generated settings. Neither observation establishes Windows or macOS interoperability.

For a fresh unmanaged Windows or macOS machine the missing upstream capability is an additive, per-process, non-overridable requirements source with all effective MCP registrations, delegation and destination visible after thread injection. An alternative is a public T3 launch contract binding those guarantees and the loopback origin atomically to the process and each thread. Keep the P0 open for these hosts, real Windows 11 execution and separately authorized end-to-end planning, implementation, review, fixes, recovery and automation. No upstream change request or release is part of this check.
