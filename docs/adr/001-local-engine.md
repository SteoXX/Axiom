# 001 · Local desktop and background engine

**Accepted**

## Context

A developer may close the window during lengthy work. An early distributed system would complicate the first real feature and recovery.

## Decision

Use a modular Rust workspace and a Dioxus desktop. Keep the application boundary independent of transport. Start in-process. By M7, host scheduling in a per-user process on the local machine with local-only IPC. Keep SQLite under one writer. No remote Axiom service.

## Consequences and verification

M2 proves delivery before background hosting. M7 must close and reopen the desktop, preserve active work and prevent duplicate engine instances. Explicitly quitting the engine pauses local coordination. No scheduling can happen on a powered-off controller.
