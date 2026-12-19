# Architecture

Axiom starts as a modular Rust 2024 application. M0 through M2 use an in-process engine behind typed commands and events. M7 hosts the same engine in a per-user background process on the **same computer**. See [ADR 001](adr/001-local-engine.md), [ADR 018](adr/018-background.md) and [ADR 002](adr/002-t3-only-remote.md).

```mermaid
flowchart TD
    UI["Dioxus desktop"] --> API["Versioned local IPC"]
    API --> Engine["Scheduler and policy"]
    Engine --> State["SQLite journal and projections"]
    UI -.->|Read only| State
    Engine --> Git["Local Git and GitHub delivery"]
    Engine --> Gate{"Execution target"}
    Gate -->|Local| Local["Local T3 Code"]
    Engine --> Checks["Offline deterministic checks"]
    Gate -->|Linked| T3["Connected T3 Code"]
    T3 --> Host["T3-managed environment"]
```

[ADR 023](adr/023-functional.md) puts M9 on hold. Local and linked AI execution require T3 Code. A missing route blocks only dependent actions.

## Workspace

| Path | Owns | Dependency direction |
| --- | --- | --- |
| `apps/desktop` | Dioxus views, CSS, SVG and desktop entry point | Submits commands and reads projections |
| `crates/engine` | Typed IDs, domain policy, planning, scheduling, recovery, validation and ports | Independent of the renderer, SQLite and concrete adapters |
| `crates/providers` | T3 CLI integration | Implements engine ports |
| `crates/infrastructure` | SQLite, Git and GitHub | Implements engine ports |
| `crates/background` | Local IPC, engine lifecycle, workflow and scheduler ownership | Composes the engine and adapters |

## Background operation

On launch the desktop attaches to the local profile or starts its [background process](../crates/background/src/lib.rs). A single kernel lock protects the profile while the engine owns its journal, scheduler, adapter calls and outstanding checks. A second window attaches to the same instance. Clients submit [typed commands](../crates/background/src/protocol.rs), poll the engine revision and read current snapshots. A lost reply never causes automatic resubmission.

Closing the last window leaves work running. A profile pause blocks new admission across projects. A run pause applies only to its queue. Resume keeps earlier approvals and reservations subject to current policy. Cancellation withdraws queued work and records outstanding effects until their outcomes are known. Explicit engine quit persists a profile pause and drains owned work. Reopening after quit requires an explicit resume. See [ADR 018](adr/018-background.md) for the trust boundary, startup races, evidence and shutdown checks.

## Technology decisions

Use Tokio for cancellable I/O, Serde for versioned messages, SQLx with SQLite migrations for durable state, Petgraph for validated task graphs, Tracing for structured diagnostics, Reqwest for HTTP and Keyring for local credentials. Git CLI is the reference implementation for repository operations. Dioxus Desktop renders via the system WebView. Package a native executable for each supported target. No hosted UI, WSL or VM is required.

## Boundaries that must hold

- The engine is the sole writer of run transitions. Clients submit commands with request IDs and expected revisions, observe ordered status revisions and recover missed events from a snapshot.
- Local IPC uses a per-user Unix domain socket or Windows named pipe with user-scoped access. Keep one active engine per local profile. No inbound remote API. Distinguish closing a window from stopping the engine.
- Provider adapters expose capabilities and events. An adapter may not approve a delivery, change a host or relax a user limit. A linked repository is an opaque T3 reference. Never treat its path as local.
- Persist transitions and outgoing intent in a short transaction. Release it before subprocess, network or model calls. Stream bounded progress to the UI and store evidence separately from high-volume logs.
- Keep tokens in the OS credential store. Persist references, redacted failure summaries and scoped metadata. Avoid logging environment dumps or raw prompts by default.

## Earlier engineering slices

The M0 desktop reads an in-memory `WorkspaceSnapshot` through `Engine::workspace()`. The [headless integration test](../crates/engine/tests/workspace.rs) calls the same interface without a renderer or database. Only the desktop and engine crates are needed for this slice. In this early slice closing the window exited the process.

M1 adds the [discovery port](../crates/engine/src/provider.rs) and its [local T3 CLI adapter](../crates/providers/src/lib.rs). The [clarification engine](../crates/engine/src/clarification.rs) accepts one local request at a time. The desktop supplies a [qualified CLI](../crates/providers/src/threads.rs) and a [SQLite journal](../crates/infrastructure/src/lib.rs). Before M7 closing the desktop stopped polling. T3 owns any submitted turns. On reopening, the engine reads the last revision and checks the original project and thread. M2 adds [owned worktrees](adr/005-local-feature-worktree.md) and [independent verification](adr/006-implementation-evidence.md). The detailed lifecycle is in [orchestration](ORCHESTRATION.md).
