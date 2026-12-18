---
name: axiom-rust
description: Implement or refactor Rust code in Axiom, including Dioxus desktop, async scheduling, providers, SQLite and Git. Use for workspace bootstrap and scoped Rust changes.
---

# Rust implementation in Axiom

Read [repository instructions](../../../AGENTS.md), the selected issue and [architecture](../../../docs/ARCHITECTURE.md). Identify the smallest observable behavior and the layer that owns it. Preserve the user's work and current platform conventions.

## Choose a boundary

- For domain changes, write a pure example of an allowed and a rejected transition. Use typed IDs and explicit states. Represent an unknown result separately from failure.
- For an engine change, inject time and adapter behavior. Exercise cancellation, repeated events and restart. Keep blocking I/O off the UI runtime. Never hold a SQLite transaction or synchronous lock across external work.
- For a provider, declare capabilities first. Test a valid event, unknown fields, missing tools and lost acknowledgement. Direct adapters reject linked targets before spawning. Only connected T3 can route remote work.
- For Git or SQLite, use a temporary repository or database. Test a dirty working tree or a migration from the preceding schema. Check paths with spaces and Unicode. Use argument arrays, explicit working directories and owned cleanup.
- For Dioxus, keep view state distinct from execution state. Exercise loss of focus, keyboard navigation, both locales and a missing provider. Do not block the render loop.

## Build and check

Bootstrap only when the issue requests it. Pin a working Rust toolchain compatible with edition 2024 and commit the application lockfile. Prefer standard Rust data types, actionable errors at boundaries and focused dependencies. Explain any platform-specific behavior.

Run the narrow test first, then the [workspace checks](../../../docs/TESTING.md). Use native CI for other systems. Test agent choices offline. Keep [live qualification routes and limits](../../../docs/TESTING.md#live-qualification-budget) out of ordinary user defaults. Summarize changed behavior, files, tests, untested targets and any unresolved operation. Never describe a mocked session as live validation.
