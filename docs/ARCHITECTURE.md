# Architecture

Axiom starts as a modular Rust 2024 application. M0 through M2 use an in-process engine behind typed commands and events. M7 hosts the same engine in a per-user background process on the **same computer**. See [ADR 001](adr/001-local-engine.md) and [ADR 002](adr/002-t3-only-remote.md).

```mermaid
flowchart TD
    UI["Dioxus desktop"] --> API["Local commands and events"]
    API --> Engine["Scheduler and policy"]
    Engine --> State["SQLite journal and projections"]
    Engine --> Git["Local Git and GitHub delivery"]
    Engine --> Gate{"Execution target"}
    Gate -->|Local| Local["Direct adapter or local T3"]
    Gate -->|Linked| T3["Connected T3 Code"]
    T3 --> Host["T3-managed environment"]
```

## Initial workspace

| Path | Owns | Dependency direction |
| --- | --- | --- |
| `apps/desktop` | Dioxus views, CSS, SVG and composition | Calls the application interface |
| `crates/core` | Typed IDs, invariants, effective policies, domain errors | No I/O or UI dependencies |
| `crates/engine` | Planning, scheduling, recovery, validation and ports | Uses core and abstractions |
| `crates/providers` | T3 and local harness implementations | Implements engine ports |
| `crates/infrastructure` | SQLite, Git, GitHub, keyring and local IPC | Implements engine ports |

The composition root supplies concrete adapters. Do not create bidirectional crate dependencies. Add a background binary when lifecycle separation is needed. Avoid empty crates or a generic plugin framework until an implementation uses them.

## Technology decisions

Use Tokio for cancellable I/O, Serde for versioned messages, SQLx with SQLite migrations for durable state, Petgraph for validated task graphs, Tracing for structured diagnostics, Reqwest for HTTP and Keyring for local credentials. Git CLI is the reference implementation for repository operations. Dioxus Desktop renders via the system WebView. Package a native executable for each supported target. No hosted UI, WSL or VM is required.

## Boundaries that must hold

- The engine is the sole writer of run transitions. Clients submit commands with request IDs and expected revisions, subscribe to ordered updates and recover missed events from a snapshot.
- Local IPC uses a per-user Unix domain socket or Windows named pipe with user-scoped access. Keep one active engine per local profile. No inbound remote API. Distinguish closing a window from stopping the engine.
- Provider adapters expose capabilities and events. An adapter may not approve a delivery, change a host or relax a user limit. A linked repository is an opaque T3 reference. Never treat its path as local.
- Persist transitions and outgoing intent in a short transaction. Release it before subprocess, network or model calls. Stream bounded progress to the UI and store evidence separately from high-volume logs.
- Keep tokens in the OS credential store. Persist references, redacted failure summaries and scoped metadata. Avoid logging environment dumps or raw prompts by default.

## First engineering slice

The M0 desktop reads an in-memory `WorkspaceSnapshot` through `Engine::workspace()`. The [headless integration test](../crates/engine/tests/workspace.rs) calls the same interface without a renderer or database. Only the desktop and engine crates are needed for this slice. Closing the window exits the process.

M1 adds the [discovery port](../crates/engine/src/provider.rs) and its [local T3 CLI adapter](../crates/providers/src/lib.rs). The [clarification engine](../crates/engine/src/clarification.rs) accepts one local request at a time. The desktop supplies a [qualified CLI](../crates/providers/src/threads.rs) and a [SQLite journal](../crates/infrastructure/src/lib.rs). Closing the desktop stops polling. T3 owns any submitted turns. On reopening, the engine reads the last revision and checks the original project and thread. M2 adds [owned worktrees](adr/005-local-feature-worktree.md) and [independent verification](adr/006-implementation-evidence.md). The detailed lifecycle is in [orchestration](ORCHESTRATION.md).
