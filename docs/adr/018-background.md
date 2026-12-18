# 018 · One local engine per profile

**Proposed** · Implements [ADR 001](001-local-engine.md) for [issue #22](https://github.com/SteoXX/Axiom/issues/22). Supersedes only the window lifetime assumption in [ADR 013](013-schedule.md). Keeps [ADR 002](002-t3-only-remote.md) and the existing grant and evidence rules.

## Context

A window can close during a foreground check or after sending a request but before receiving its receipt. A second window can start at the same time. Neither event should grant another attempt or interrupt the current owner.

## Decision

The desktop launches a separate copy of its executable in engine mode. That process enters the engine before any WebView is constructed. The headless executable uses the same [entry point](../../crates/background/src/lib.rs). A process must claim an exclusive kernel file lock in the canonical profile before opening SQLite or binding an endpoint. Losing contenders exit. The operating system releases the lock on process death. A stale PID or the mere existence of the lock file conveys no authority.

Use an absolute, private profile on a local disk. Unix requires the profile owner to match the effective user and rejects group or world write access. The Unix socket lives under a private per-user directory in `/tmp` to fit the macOS path limit. Both peers verify the effective user ID. Only the lock holder may remove a stale, user-owned socket. On Windows use a named pipe with a protected access list for the current user's SID, first-instance protection and rejection of remote clients. The client checks the owner before sending data. The endpoint name uses a digest of the canonical profile path. It carries no credential. Programs running as the same user share the trust boundary.

The [versioned protocol](../../crates/background/src/protocol.rs) uses one length-prefixed JSON request and response per connection. Reject frames above 32 MiB. A handshake returns an engine instance ID, an ordered revision within that instance and the current profile control revision. Clients poll status and refresh journal projections when the revision changes or a new instance appears. Stale clients cannot mutate a replacement process. Run actions still require the corresponding workflow snapshot.

[Schema 17](../../crates/infrastructure/migrations/0017_coordination.sql) durably records the profile pause and claims each mutating transport request ID before dispatch. It stores no request body or response in the replay table. The workflow journals remain responsible for intent and effect receipts. Missing acknowledgements require inspection of the original state. A duplicate request ID returns an uncertain outcome and never repeats the command. A crash after the claim alone cannot prove dispatch.

## Consequences

| Action | Observable effect |
| --- | --- |
| Close a window | Detach that client. The engine retains accepted work and pending checks, even with no clients. |
| Pause a run | Withhold new grants for that run. Other runs can proceed. |
| Pause the engine | Persist the profile pause. Block new reservations and standalone starts across the profile. Already admitted work can finish. |
| Resume | Lift only the corresponding pause. Keep individual run controls, current policy, existing attempts and uncertain leases. |
| Cancel a run | Withdraw queued tasks and mark active leases for cancellation until their outcomes are known. Keep evidence and checkouts. The qualified T3 CLI cannot stop a submitted turn. |
| Quit the engine | Persist a profile pause, stop accepting requests and drain owned work before releasing the profile lock. A quit acknowledgement alone cannot prove the process has exited. A new launch starts paused until explicit resume. |

The engine inherits its launcher environment. Windows request discovery, link inventory, planning links and worker eligibility over IPC. The desktop receives availability without a launcher, credential or pool identity. Saving a history filter compares the previously displayed value inside the same write transaction. Quit and restart to apply changes to the provider installation or profile. No engine is installed on a linked target. No network listener, remote scheduling route or automatic login service is added. A powered-off controller cannot advance local steps.

## Verification

Run `cargo test --locked -p axiom-background` for the [real process tests](../../crates/background/tests/process.rs), malformed frames, duplicate requests and stale controls. The Linux [worker scenario](../../crates/background/tests/active/mod.rs) uses a scripted local CLI and a real disposable Git checkout. It holds a foreground check across client detachment, starts a competing process, then verifies one grant, one effect and completion with no windows. The cancellation scenario retains the lease until the check exits. Run `cargo test --locked -p axiom-infrastructure --test planning global_pause` and `cargo test --locked -p axiom-infrastructure --lib coordination` for admission, migration and restart. Native named-pipe and macOS socket behavior require their respective CI hosts. These deterministic tests do not establish live T3 interoperability.
