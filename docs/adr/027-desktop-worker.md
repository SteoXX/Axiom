# 027 · Bind one dedicated worker home to the local engine

**Proposed** · Extends [018](018-background.md) and [025](025-native.md) for [#82](https://github.com/SteoXX/Axiom/issues/82).

## Decision

IPC 9 carries private setup fields, a service revision and explicit save, start and stop actions. A profile has one process owner. On Linux it loads a private create-only record before reconciliation and binds the same worker home to every T3 child, including discovery, recovery and policy reads. Keep launcher overrides separate from persisted defaults. Never change the process environment or write provider settings. A new workspace can choose its own executable paths and initialize an empty directory on explicit consent. Preserve existing workspaces and block incompatible home overrides.

Use the existing durable transport claim before effects. Refuse a stale service revision or concurrent mutation. Hold the service handle in the engine across client detachment. Do not stop a server by PID or adopt an external process. Refuse a service stop when work is running or an original reservation needs inspection. A lost response requires another observation. Only a separate explicit action may start the service again.

[Public T3 commands](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/cli.md) expose per-thread options. [Managed policy](https://github.com/pingdotgg/t3code/blob/v0.1.16/docs/user/managed-policy.md#what-a-policy-does-not-cover) excludes enforcement on provider CLIs. Keep the existing Linux process-scoped requirements overlay and receipt. No supported Windows or macOS equivalent was established. Machine administrator policy changes are outside setup authority.

## Consequences

The [operating procedure and tests](../m12b-setup.md) distinguish detection, cached model metadata, provider eligibility and actual authorization. Axiom cannot verify remaining quota, paid access or live entitlement from an offline cache. Existing provider, routing, execution and accounting decisions still apply.
