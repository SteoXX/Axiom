# 032 · Verify native worker authority separately from process ownership

**Proposed** · [#89](https://github.com/SteoXX/Axiom/issues/89). Extends [018](018-background.md) and supersedes the Linux-only setup boundary and blanket prohibition on dedicated T3 settings in [027](027-desktop-worker.md). Personal profiles, machine policy and Linux setup retain their existing rules.

## Context

A T3 CLI can describe its own service without proving which tools an underlying provider can use. A process group cannot impose an MCP allowlist. Equally, creating a private folder, checking availability, reading an original receipt and stopping a child require no provider authorization. A single platform-wide gate hid these differences.

## Decision

Use one engine, one create-only worker home and the existing durable operation claim on every desktop. Keep the existing Linux launcher. On Windows and macOS allow a separate explicit start only with a compatible administrator-owned policy already in force. Require an effective configuration probe in addition to the static file. Never install, replace or weaken system policy.

On first native start, following version, account and policy checks, create only the fixed Codex instance in the dedicated T3 settings file. Pin the absolute executable as T3 can rebuild PATH from a login shell. Reject a temporary Codex override, an existing customization, a linked login file or subsequent drift. Keep secrets in provider-managed storage. The engine never logs in or copies tokens.

Keep the Windows job or macOS guardian in the engine across window closes. Qualify through the original child, its runtime endpoint and T3 policy report. Run machine configuration probes in empty temporary homes with ephemeral credentials. Require the current T3 instance to report a personal ChatGPT account and available native quota before admitting new work. Managed accounts can add cloud policy that a machine-only probe cannot verify. Hold the home lock until cleanup. Native proof exists only in memory. Recheck before a new effect. Retain the same finite capacity, grant, turn journal, model checks, budget and consent requirements. Recovery inspects the original project and thread, including after a lost reply. A restart confers no authority to send again.

## Consequences

The [native contract](../m12e-native.md) is conditional. Machines without matching policy keep offline work, private setup, discovery and eligible recovery. A process-scoped upstream mechanism would remove the dependency on existing administrator policy. These controls assume trusted tools, projects and a private user account. They cannot contain hostile same-user code. Neither T3 nor Axiom can revoke an already submitted request by killing a local process.

## Verification

Run the [native checks](../TESTING.md#native-worker-verification). Change the origin without changing the PID, remove a delegation requirement, introduce an alternate route and lose a launch acknowledgement. Expect blocked admission, protected stop while work is pending and one original effect. Test real provider behavior separately under explicit authorization.
